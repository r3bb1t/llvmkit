//! The permission to change a module's layout, separated from the module's
//! data.
//!
//! llvmkit stores IR behind interior mutability and mutates through
//! `&Module`, so on its own no borrow ends when an instruction is erased or a
//! block is terminated. A builder that remembers where it inserts, or a
//! witness that remembers where an instruction was, could then be invalidated
//! behind its back. A [`LayoutToken`] is the one permission for those edits.
//! A builder and every edit that can invalidate a position borrow it `&mut`,
//! so the borrow checker admits one editor at a time. This is the token half
//! of GhostCell's design (Yanovski, Dang, Jung, Dreyer, *GhostCell: Separating
//! Permissions from Data in Rust*, 2021). The cell half needs `unsafe`, and
//! llvmkit's storage is already safe, so this token is pure permission.
//!
//! Design and decisions: `docs/design/layout-token-design.md`.
//!
//! No upstream counterpart: LLVM's `IRBuilder` and `Instruction` mutators
//! need no permission, and two `IRBuilder`s over one block are legal there.

use core::marker::PhantomData;

use super::basic_block::BasicBlock;
use super::block_state::Unterminated;
use super::capability::CanMutate;
use super::function::{BlockPlacement, FunctionValue};
use super::ir_builder::{IrBuilder, PositionedAtEnd, no_folder::NoFolder};
use super::marker::{Dyn, ReturnMarker};
use super::metadata::{DebugRecord, MetadataAttachmentKind, MetadataId};
use super::pass_context::ModuleEditor;
use super::value_id::{FunctionId, ValueId};
use crate::module::{Module, ModuleBrand, ModuleId, Unverified};
use crate::{IrError, IrResult};

/// The permission to change one module's layout: which instructions are in
/// which block, and in what order.
///
/// Minted by [`Module::layout_token`], which borrows the module `&mut`, so at
/// most one token over a module exists at a time — the borrow checker's
/// guarantee, with no run-time flag. The module is read through the token
/// ([`module`](Self::module)) while it lives. Not `Copy`, not `Clone`.
///
/// A builder holds it `&mut` for as long as the builder lives, so while a
/// builder is positioned, nothing else can terminate its block, erase its
/// anchor, or split either away.
pub struct LayoutToken<'m, B: ModuleBrand> {
    module: &'m Module<B, Unverified>,
}

impl<'m, B: ModuleBrand> LayoutToken<'m, B> {
    /// The layout may expose a shared module reference. That reference
    /// cannot issue another token while this loan is live.
    pub(super) fn over(module: &'m mut Module<B, Unverified>) -> Self {
        Self { module }
    }

    /// Lend authority to one pass or edit phase. The pipeline cannot
    /// lend again until this member's borrow ends.
    pub(super) fn reborrow(&mut self) -> LayoutToken<'_, B> {
        LayoutToken {
            module: self.module,
        }
    }

    /// Verifier fixtures intentionally construct malformed IR while
    /// retaining raw slots and borrowing types from the same module.
    #[cfg(test)]
    pub(super) fn for_verifier_fixture(module: &'m Module<B, Unverified>) -> Self {
        Self { module }
    }

    /// The module this token is the permission for. The returned reference
    /// lives as long as the token's borrow of the module, not as long as
    /// this call's borrow of the token, so it stays usable while a builder
    /// holds the token `&mut`.
    #[inline]
    pub fn module(&self) -> &'m Module<B, Unverified> {
        self.module
    }

    /// Crate-internal: refuse this token for an edit of a handle of another
    /// module ([`IrError::ForeignLayoutToken`], which names the token
    /// argument; a second handle of another module is
    /// [`IrError::ForeignValueId`]). Two modules of a shared brand (every
    /// `Module::dynamic` is `DynBrand`) have tokens of one type, so the brand
    /// cannot tell them apart; the module tag does (D7).
    pub(crate) fn admit(&self, owner: ModuleId) -> IrResult<()> {
        if self.module.core_ref().id() == owner {
            Ok(())
        } else {
            Err(IrError::ForeignLayoutToken)
        }
    }
}

impl<B: ModuleBrand> core::fmt::Debug for LayoutToken<'_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LayoutToken")
            .field("module", &self.module.core_ref().id())
            .finish()
    }
}

/// A loan to construct constant users and publish their reverse edges.
/// A constant returned by this loan lives in the module, independently of
/// the temporary permission to create it.
#[derive(crate::Branded)]
#[branded(Debug)]
pub struct ConstantWriter<'edit, 'ctx, B: ModuleBrand> {
    owner: crate::module::ModuleRef<'ctx, B>,
    _loan: PhantomData<&'edit mut ()>,
}

/// Authority to append a constant with operands to this owner's interner.
/// This is a shared projection of a live writer loan, scoped to a single
/// operation. Nested folds can reuse it without taking another layout
/// loan. It grants no ability to rewrite, move or retire an operand.
#[derive(Clone, Copy)]
pub(crate) struct ConstantPublication<'loan>(&'loan crate::llvm_context::Context);

impl<'loan> ConstantPublication<'loan> {
    #[inline]
    pub(crate) fn context(self) -> &'loan crate::llvm_context::Context {
        self.0
    }

    #[inline]
    pub(crate) fn during_edit(edit: &'loan crate::module::PendingSemanticEdit<'_>) -> Self {
        Self(edit.core().context())
    }

    #[inline]
    pub(crate) fn from_globals<B: ModuleBrand>(
        writer: &'loan mut crate::Globals<'_, '_, B>,
    ) -> Self {
        Self(writer.module().context())
    }

    #[inline]
    pub(crate) fn from_patch<'m, 'r, 'ctx, B, R>(
        writer: &'loan mut crate::FnPatch<'m, 'r, 'ctx, B, R>,
    ) -> Self
    where
        B: ModuleBrand + 'ctx,
        R: crate::FunctionAnalysisList<'ctx, B>,
        'ctx: 'm + 'r,
    {
        Self(writer.module().context())
    }

    #[inline]
    pub(crate) fn from_folder<B: ModuleBrand>(writer: crate::FoldWriter<'loan, B>) -> Self {
        Self(writer.owner().context())
    }
}

impl<'edit, 'ctx, B: ModuleBrand> ConstantWriter<'edit, 'ctx, B> {
    #[inline]
    pub(crate) fn admit_user(
        self,
    ) -> IrResult<(
        crate::module::ModuleRef<'ctx, B>,
        ConstantPublication<'edit>,
    )>
    where
        'ctx: 'edit,
    {
        let owner = self.module()?;
        Ok((owner, ConstantPublication(owner.context())))
    }
}

impl<'ctx, B: ModuleBrand> ConstantWriter<'_, 'ctx, B> {
    /// Lend the same writer to one nested construction.
    #[inline]
    pub fn reborrow(&mut self) -> ConstantWriter<'_, 'ctx, B> {
        ConstantWriter {
            owner: self.owner,
            _loan: PhantomData,
        }
    }

    pub(super) fn module(&self) -> IrResult<crate::module::ModuleRef<'ctx, B>> {
        self.owner.module().require_publishable()?;
        Ok(self.owner)
    }
}

impl<'ctx, B: ModuleBrand> LayoutToken<'ctx, B> {
    /// Borrow the authority to construct constants with operands.
    pub fn constants(&mut self) -> ConstantWriter<'_, 'ctx, B> {
        ConstantWriter {
            owner: self.module.capability_ref(),
            _loan: PhantomData,
        }
    }
}

/// A function-body editor that can only loan block declarations and emission.
/// Its matching [`BodyOperands`] permission is needed to restore the layout.
#[derive(crate::Branded)]
#[branded(Debug)]
pub struct FunctionEmission<'ctx, B: ModuleBrand> {
    layout: LayoutToken<'ctx, B>,
    function: FunctionValue<'ctx, Dyn, B>,
}

/// Permission to build operands while the matching [`FunctionEmission`] emits
/// blocks. No operand method can remove a value or reposition a builder.
#[derive(crate::Branded)]
#[branded(Debug)]
pub struct BodyOperands<'ctx, B: ModuleBrand> {
    module: &'ctx Module<B, Unverified>,
}

/// Disjoint construction permissions for one function body.
#[derive(crate::Branded)]
#[branded(Debug)]
pub struct FunctionWriters<'ctx, B: ModuleBrand> {
    pub body: FunctionEmission<'ctx, B>,
    pub operands: BodyOperands<'ctx, B>,
}

impl<'ctx, B: ModuleBrand> LayoutToken<'ctx, B> {
    /// Create a context-owned inline assembly operand. During function
    /// emission, use the matching [`BodyOperands::inline_asm`] permission.
    pub fn inline_asm(
        &mut self,
        fn_ty: crate::FunctionType<'ctx, B, impl crate::Capability>,
        asm: impl Into<String>,
        constraints: impl Into<String>,
        options: crate::InlineAsmOptions,
    ) -> IrResult<crate::InlineAsm<'ctx, B>> {
        BodyOperands {
            module: self.module,
        }
        .inline_asm(fn_ty, asm, constraints, options)
    }

    /// Split the layout to read a function's operands while building blocks.
    /// The split consumes the token. Use [`FunctionEmission::finish`] to reunite
    /// the permissions when no loan on either side remains.
    pub fn into_function_body(
        self,
        function: FunctionValue<'ctx, Dyn, B>,
    ) -> IrResult<FunctionWriters<'ctx, B>> {
        let function = function.admitted_at(self.module.capability_ref())?;
        let operands = BodyOperands {
            module: self.module,
        };
        Ok(FunctionWriters {
            body: FunctionEmission {
                layout: self,
                function,
            },
            operands,
        })
    }
}

impl<'ctx, B: ModuleBrand> FunctionEmission<'ctx, B> {
    /// Lend the block writers for the function admitted by this split.
    pub fn writers(&mut self) -> BlockWriters<'_, 'ctx, B> {
        self.layout.writers_for_admitted(self.function)
    }

    /// Reunite the two permissions, checking their dynamic module identities.
    pub fn finish(self, operands: BodyOperands<'ctx, B>) -> IrResult<LayoutToken<'ctx, B>> {
        self.layout.admit(operands.module().core_ref().id())?;
        Ok(self.layout)
    }
}

impl<'ctx, B: ModuleBrand> BodyOperands<'ctx, B> {
    /// Rewriting a pending operand retires old constants. It needs both
    /// halves of the body split, so an iterator or folder cannot trigger
    /// retirement behind a builder or constant writer that admitted them.
    pub fn resolve_at_end(
        &mut self,
        builder: &mut IrBuilder<'_, 'ctx, B, NoFolder, PositionedAtEnd, Dyn>,
        reference: crate::ForwardRefValue<'ctx, B>,
        definition: crate::Value<'ctx, B>,
    ) -> IrResult<()> {
        let owner = builder.mutable_ref();
        if self.module.core_ref().id() != owner.id() {
            return Err(IrError::ForeignLayoutToken);
        }
        crate::constants::replace_placeholder_uses_with(
            builder.publication_authority(),
            reference.as_constant(),
            definition,
        )
    }

    /// The same joint permission after publishing a terminator.
    pub fn resolve_between_blocks(
        &mut self,
        emission: &mut BlockEmission<'_, 'ctx, B>,
        reference: crate::ForwardRefValue<'ctx, B>,
        definition: crate::Value<'ctx, B>,
    ) -> IrResult<()> {
        emission.layout.admit(self.module.core_ref().id())?;
        reference.replace_all_uses_with(emission.layout, definition)
    }

    pub(crate) fn module(&self) -> &'ctx Module<B, Unverified> {
        self.module
    }

    /// Construct a constant without disturbing the current insertion point.
    pub fn constants(&mut self) -> ConstantWriter<'_, 'ctx, B> {
        ConstantWriter {
            owner: self.module().capability_ref(),
            _loan: PhantomData,
        }
    }
}

/// Disjoint permissions for a producer that reads forward labels while
/// emitting a function body. Neither grant can outlive the layout loan.
pub struct BlockWriters<'edit, 'ctx, B: ModuleBrand> {
    /// Append an empty label without disturbing a positioned builder.
    pub declarations: ForwardBlocks<'edit, 'ctx, B>,
    /// Emit, reorder and attach at an admitted block.
    pub emission: BlockEmission<'edit, 'ctx, B>,
}

/// Restricted authority to append initially empty blocks to a function.
/// This is useful while reading forward label references. It cannot change
/// an existing block, insert an instruction or remove an identity.
pub struct ForwardBlocks<'edit, 'ctx, B: ModuleBrand, R: ReturnMarker = Dyn> {
    function: FunctionValue<'ctx, R, B>,
    _loan: PhantomData<&'edit mut ()>,
}

/// The instruction side of a forward-declaring construction loan. Header
/// reordering and attachment updates need the builder to have been released.
pub struct BlockEmission<'edit, 'ctx, B: ModuleBrand> {
    layout: &'edit mut LayoutToken<'ctx, B>,
}

impl<'ctx, B: ModuleBrand> LayoutToken<'ctx, B> {
    pub(super) fn block_declarations<R: ReturnMarker, C: CanMutate>(
        &mut self,
        function: FunctionValue<'ctx, R, B, C>,
    ) -> IrResult<ForwardBlocks<'_, 'ctx, B, R>> {
        let function = function.admitted_at(self.module.capability_ref())?;
        Ok(ForwardBlocks {
            function,
            _loan: PhantomData,
        })
    }

    /// Lend the disjoint operations needed by a producer that encounters
    /// forward label references in the middle of a block. Neither part can
    /// obtain an unrestricted layout token or outlive this borrow.
    pub fn forward_blocks(
        &mut self,
        function: FunctionValue<'ctx, Dyn, B>,
    ) -> IrResult<BlockWriters<'_, 'ctx, B>> {
        let function = function.admitted_at(self.module.capability_ref())?;
        Ok(self.writers_for_admitted(function))
    }

    fn writers_for_admitted(
        &mut self,
        function: FunctionValue<'ctx, Dyn, B>,
    ) -> BlockWriters<'_, 'ctx, B> {
        BlockWriters {
            declarations: ForwardBlocks {
                function,
                _loan: PhantomData,
            },
            emission: BlockEmission { layout: self },
        }
    }
}

impl<'ctx, B: ModuleBrand> ModuleEditor<'ctx, B> {
    /// The new block borrows the module, while the declaration permission
    /// lasts only for this reborrow of the editor.
    pub(super) fn block_declarations_by_id<R: ReturnMarker>(
        &mut self,
        function: FunctionId<R, B>,
    ) -> IrResult<ForwardBlocks<'_, 'ctx, B, R>> {
        Ok(ForwardBlocks {
            function: self.module_mut().resolve(function)?,
            _loan: PhantomData,
        })
    }
}

impl<'ctx, B: ModuleBrand, R: ReturnMarker> ForwardBlocks<'_, 'ctx, B, R> {
    /// Declare a function-local sentinel during parsing. Neither this nor
    /// its resolution can remove or reposition a block or instruction.
    pub fn forward_ref_value_placeholder(
        &mut self,
        ty: crate::Type<'ctx, B>,
    ) -> IrResult<crate::ForwardRefValue<'ctx, B>> {
        self.function
            .module
            .forward_ref_value_placeholder(self.publication_authority(), ty)
    }

    /// Publish one new label through the admitted function's symbol table.
    pub fn append<Name: Into<String>>(
        &mut self,
        name: Name,
    ) -> IrResult<BasicBlock<'ctx, R, Unterminated, B>> {
        let name = name.into();
        let prepared = self
            .function
            .data()
            .symbol_table
            .prepare_local_name(&name)?;
        let edit = self.publication_authority().begin_semantic_edit()?;
        let block =
            self.function
                .insert_basic_block_unchecked(&edit, BlockPlacement::End, prepared);
        edit.complete();
        Ok(block)
    }
}

impl<'ctx, B: ModuleBrand> BlockEmission<'_, 'ctx, B> {
    /// Reorder the uses of a value between blocks, including the final
    /// use-list directives parsed after all blocks in the function.
    pub fn sort_use_list(
        &mut self,
        value: crate::Value<'ctx, B>,
        indexes: &[u32],
    ) -> Result<(), crate::UseListOrderError> {
        value.sort_use_list(self.layout, indexes)
    }

    /// Place the definition of a previously referenced label at the end.
    pub fn move_to_end(
        &mut self,
        function: FunctionValue<'ctx, Dyn, B>,
        block: BasicBlock<'ctx, Dyn, Unterminated, B>,
    ) -> IrResult<()> {
        function.move_basic_block_to_end(self.layout, block)
    }

    /// Build the instructions as written, preserving constant operations.
    pub fn at_end(
        &mut self,
        block: BasicBlock<'ctx, Dyn, Unterminated, B>,
    ) -> IrResult<IrBuilder<'_, 'ctx, B, NoFolder, PositionedAtEnd, Dyn>> {
        IrBuilder::with_folder(self.layout, NoFolder).try_position_at_end(block)
    }

    /// Apply an attachment after completing the block.
    pub fn set_instruction_metadata(
        &mut self,
        instruction: ValueId<B>,
        kind: MetadataAttachmentKind,
        node: MetadataId<B>,
    ) -> IrResult<()> {
        self.layout
            .set_instruction_metadata(instruction, kind, node)
    }

    /// Register the debug uses of an instruction, including a terminator.
    pub fn push_instruction_debug_record(
        &mut self,
        instruction: ValueId<B>,
        record: DebugRecord<B>,
    ) -> IrResult<()> {
        self.layout
            .push_instruction_debug_record(instruction, record)
    }
}

/// llvmkit-specific. LLVM IRBuilder has no layout loan. Check the signature
/// of the internal constructor itself, since calling it with a mutable
/// reference would also compile if it accepted a shared reference.
#[cfg(test)]
#[test]
fn layout_issuance_requires_an_exclusive_loan() -> IrResult<()> {
    use crate::DynBrand;

    fn issue<'loan>(
        owner: &'loan mut Module<DynBrand>,
        constructor: impl FnOnce(&'loan mut Module<DynBrand>) -> LayoutToken<'loan, DynBrand>,
    ) -> LayoutToken<'loan, DynBrand> {
        constructor(owner)
    }

    let mut owner = Module::dynamic("layout").expect("create test module");
    let mut layout = issue(&mut owner, LayoutToken::over);
    let node = layout.metadata_reserve()?;
    assert!(owner.metadata_get(node).is_some());
    Ok(())
}

impl<'ctx, B: ModuleBrand> ConstantWriter<'_, 'ctx, B> {
    pub(super) fn publication_owner(&self) -> &'ctx crate::module::ModuleCore {
        self.owner.module()
    }
}

impl<'ctx, B: ModuleBrand, R: ReturnMarker> ForwardBlocks<'_, 'ctx, B, R> {
    pub(super) fn publication_owner(&self) -> &'ctx crate::module::ModuleCore {
        self.function.module.module()
    }
}
