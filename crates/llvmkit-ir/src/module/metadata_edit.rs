//! Append-only metadata publication for forward declarations, and replacement
//! under exclusive layout authority. LLVM's ValueAsMetadata::handleRAUW and
//! DIArgList::handleChangedOperand correspond to the reverse-edge edits here.

use super::{
    IsConstant, LayoutToken, MetadataId, MetadataKind, MetadataSlot, ModuleBrand, ModuleRef,
    PendingSemanticEdit, PublicationAuthority, SpecializedMetadataNode, StoredBrand, Value,
    ValueData, ValueId, ValueKindData, ValueSlot,
};
use crate::value::{UseListStorage, ValueUse};
use crate::{BodyOperands, IrResult, Module, ModuleEditor, Unverified};

/// Append metadata and wrap it as a value while parsing operands. This
/// grant cannot replace a node or change an existing attachment.
#[derive(crate::Branded)]
#[branded(Debug)]
pub struct MetadataDeclarations<'edit, 'ctx, B: ModuleBrand> {
    module: &'ctx Module<B, Unverified>,
    authority: PublicationAuthority<'edit, 'ctx>,
}

impl<'ctx, B: ModuleBrand> BodyOperands<'ctx, B> {
    /// Borrow append authority while the instruction builder holds the layout.
    pub fn metadata(&mut self) -> MetadataDeclarations<'_, 'ctx, B> {
        MetadataDeclarations {
            module: self.module(),
            authority: self.publication_authority(),
        }
    }
}

impl<'ctx, B: ModuleBrand> MetadataDeclarations<'_, 'ctx, B> {
    /// Append a node after checking all nested metadata and value operands.
    /// A reference aliases its target. An interned string reuses its slot.
    pub fn metadata_node(&mut self, kind: MetadataKind<B>) -> IrResult<MetadataId<B>> {
        let core = self.authority.core();
        let kind = kind.into_stored(ModuleRef::new(core))?;
        match &kind {
            MetadataKind::Ref(id) => {
                core.require_coherent()?;
                return Ok(MetadataId::from_stored(*id));
            }
            MetadataKind::String(text) => {
                core.require_coherent()?;
                if let Some(slot) = core.metadata.borrow().string_slot(text) {
                    return Ok(MetadataId::from_raw(core.id(), slot));
                }
            }
            _ => {}
        }
        let edit = self.authority.begin_semantic_edit()?;
        let id = edit.push_metadata(kind);
        edit.complete();
        Ok(MetadataId::from_stored(id))
    }

    /// Reserve an empty tuple for a forward reference. The layout writer can
    /// fill it later with [`LayoutToken::metadata_set`], including a cycle.
    pub fn metadata_reserve(&mut self) -> IrResult<MetadataId<B>> {
        self.metadata_node(MetadataKind::Tuple {
            distinct: false,
            operands: Vec::new(),
        })
    }

    /// Get or create a wrapper as in `MetadataAsValue::get`. Its identity
    /// follows the metadata slot across definition of a forward reference.
    pub fn metadata_as_value(&mut self, md: MetadataId<B>) -> IrResult<Value<'ctx, B>> {
        let core = self.authority.core();
        let slot = core.metadata_slot_of(md)?;
        core.require_coherent()?;
        if let Some(&id) = core.metadata_as_value_cache.borrow().get(&slot) {
            return Ok(Value::from_parts(
                id,
                self.module.capability_ref(),
                core.ctx.metadata(),
            ));
        }
        let edit = self.authority.begin_semantic_edit()?;
        let ty = core.ctx.metadata();
        let id = edit.push_value(ValueData {
            ty,
            name: crate::publication_cell::PublicationStorage::new(None),
            debug_loc: None,
            kind: ValueKindData::MetadataAsValue(slot),
            use_list: UseListStorage::new(),
        });
        core.metadata_as_value_cache.write(&edit).insert(slot, id);
        edit.complete();
        Ok(Value::from_parts(id, self.module.capability_ref(), ty))
    }
}

impl<'ctx, B: ModuleBrand> LayoutToken<'ctx, B> {
    /// Borrow the append-only portion of the metadata writer.
    pub fn metadata_declarations(&mut self) -> MetadataDeclarations<'_, 'ctx, B> {
        MetadataDeclarations {
            module: self.module(),
            authority: self.publication_authority(),
        }
    }

    /// Intern a metadata string, as in `MDString::get`. Run the caller's
    /// conversion before borrowing the arena.
    pub fn metadata_string(&mut self, text: impl Into<String>) -> IrResult<MetadataId<B>> {
        self.metadata_node(MetadataKind::String(text.into()))
    }

    /// Create a metadata tuple as in `MDTuple::get`.
    pub fn metadata_tuple(
        &mut self,
        operands: impl AsRef<[MetadataId<B>]>,
    ) -> IrResult<MetadataId<B>> {
        self.metadata_tuple_with_distinct(false, operands)
    }

    /// Create a tuple after admitting every operand against this module.
    pub fn metadata_tuple_with_distinct(
        &mut self,
        distinct: bool,
        operands: impl AsRef<[MetadataId<B>]>,
    ) -> IrResult<MetadataId<B>> {
        let core = self.module().core_ref();
        let operands = operands
            .as_ref()
            .iter()
            .map(|id| id.into_stored(core.id()))
            .collect::<IrResult<Vec<_>>>()?;
        let edit = self.publication_authority().begin_semantic_edit()?;
        let id = edit.push_metadata(MetadataKind::Tuple { distinct, operands });
        edit.complete();
        Ok(MetadataId::from_stored(id))
    }

    /// Register a constant and its metadata use in one publication.
    pub fn metadata_constant(
        &mut self,
        constant: impl IsConstant<'ctx, B>,
    ) -> IrResult<MetadataId<B>> {
        self.metadata_node(MetadataKind::Constant(
            constant.as_constant().as_erased().id(),
        ))
    }

    /// Create a specialized debug node after admitting its fields.
    pub fn metadata_specialized(
        &mut self,
        node: SpecializedMetadataNode<B>,
    ) -> IrResult<MetadataId<B>> {
        self.metadata_node(MetadataKind::Specialized(node))
    }

    /// Store a node after checking nested IDs against this owner.
    pub fn metadata_node(&mut self, kind: MetadataKind<B>) -> IrResult<MetadataId<B>> {
        self.metadata_declarations().metadata_node(kind)
    }

    /// Reserve a slot for a forward reference.
    pub fn metadata_reserve(&mut self) -> IrResult<MetadataId<B>> {
        self.metadata_declarations().metadata_reserve()
    }

    /// Get or create the unique value wrapping this metadata slot.
    pub fn metadata_as_value(&mut self, md: MetadataId<B>) -> IrResult<Value<'ctx, B>> {
        self.metadata_declarations().metadata_as_value(md)
    }

    /// Replace the contents of a metadata slot. Its identity survives, but
    /// observations of the old contents expire. Validate all incoming IDs
    /// before touching any existing edge.
    pub fn metadata_set(&mut self, id: MetadataId<B>, kind: MetadataKind<B>) -> IrResult<()> {
        let core = self.module().core_ref();
        let slot = core.metadata_slot_of(id)?;
        let kind = kind.into_stored(ModuleRef::new(core))?;
        let edit = self.publication_authority().begin_semantic_edit()?;
        {
            let mut store = core.metadata.write(&edit);
            if let Some(old) = store.get(slot) {
                for id in old.value_operands() {
                    edit.remove_use(id.slot_trusting_same_module(), ValueUse::Metadata(slot));
                }
            }
            edit.register_metadata_values(slot, &kind);
            store.set(slot, kind);
        }
        edit.complete();
        Ok(())
    }
}

impl PendingSemanticEdit<'_> {
    fn register_metadata_values(&self, slot: MetadataSlot, kind: &MetadataKind<StoredBrand>) {
        for id in kind.value_operands() {
            self.add_use(id.slot_trusting_same_module(), ValueUse::Metadata(slot));
        }
    }

    /// The caller has admitted or constructed the operands in this owner.
    pub(crate) fn push_metadata(&self, kind: MetadataKind<StoredBrand>) -> MetadataId<StoredBrand> {
        let core = self.core();
        let mut store = core.metadata.write(self);
        let (slot, node) = store.push(kind);
        self.register_metadata_values(slot, node);
        MetadataId::from_raw(core.id(), slot)
    }

    /// A compound flag edit already reserved its one publication.
    pub(super) fn intern_metadata_string(&self, text: String) -> MetadataId<StoredBrand> {
        let core = self.core();
        if let Some(slot) = core.metadata.borrow().string_slot(&text) {
            return MetadataId::from_raw(core.id(), slot);
        }
        self.push_metadata(MetadataKind::String(text))
    }

    /// The enclosing RAUW migrates all reverse edges. Rewrite every occurrence
    /// and retire any observations of the old node, including through cycles.
    pub(crate) fn rewrite_metadata_value(
        &self,
        slot: MetadataSlot,
        from: ValueSlot,
        to: ValueSlot,
    ) {
        let replace = |value_id: &mut ValueId<StoredBrand>| {
            if value_id.slot_trusting_same_module() == from {
                *value_id = ValueId::from_raw(value_id.tag(), to);
            }
        };
        match self.core().metadata.write(self).get_mut(slot) {
            Some(MetadataKind::Constant(value_id)) => replace(value_id),
            Some(MetadataKind::ArgList { arguments }) => arguments.iter_mut().for_each(replace),
            _ => {}
        }
    }
}

impl<'ctx, B: ModuleBrand> ModuleEditor<'ctx, B> {
    /// Reserve a forward metadata reference during a module rewrite.
    pub fn metadata_reserve(&mut self) -> IrResult<MetadataId<B>> {
        self.borrow_layout().metadata_reserve()
    }

    /// Define or replace a metadata node during a module rewrite.
    pub fn metadata_set(&mut self, id: MetadataId<B>, kind: MetadataKind<B>) -> IrResult<()> {
        self.borrow_layout().metadata_set(id, kind)
    }

    /// Create a specialized node during a module rewrite.
    pub fn metadata_specialized(
        &mut self,
        node: SpecializedMetadataNode<B>,
    ) -> IrResult<MetadataId<B>> {
        self.borrow_layout().metadata_specialized(node)
    }

    /// Create a tuple during a module rewrite.
    pub fn metadata_tuple(
        &mut self,
        operands: impl AsRef<[MetadataId<B>]>,
    ) -> IrResult<MetadataId<B>> {
        self.borrow_layout().metadata_tuple(operands)
    }

    /// Register a constant metadata operand during a module rewrite.
    pub fn metadata_constant(
        &mut self,
        constant: impl IsConstant<'ctx, B>,
    ) -> IrResult<MetadataId<B>> {
        let id = constant.as_constant().as_erased().id();
        self.borrow_layout()
            .metadata_node(MetadataKind::Constant(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instr_types::Opcode;
    use crate::value::ValueSlotAccess;
    use crate::{
        IrError, Linkage, MetadataAttachmentKind, MetadataField, MetadataFieldValue,
        SpecializedMetadataKind, VerifierRule,
    };

    /// llvmkit-specific. ValueAsMetadata::handleDeletion and
    /// DIArgList::handleChangedOperand account for the value disappearing.
    /// Here every occurrence keeps the instruction live until replaced.
    #[test]
    fn metadata_replacement_releases_the_last_instruction_use() -> IrResult<()> {
        use crate::IrBuilder;
        use crate::iter::BlockCursor;

        let mut module = Module::dynamic("erasure")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let f = layout
            .globals()
            .add_typed_function::<(), (i32,), _>("f", Linkage::External)?;
        let function = ir.resolve(f)?;
        let (param,) = function.params();
        let entry = function.append_basic_block(&mut layout, "entry")?;
        let builder = IrBuilder::at_end(&mut layout, entry)?;
        let result = builder.int_add(param, 1_i32, "temporary")?;
        let value = ir.resolve(result)?.as_erased();
        let (inst, cursor) = BlockCursor::at_start(builder.into_insert_block())
            .step()
            .expect("definition");
        let arguments = MetadataKind::ArgList {
            arguments: vec![value.id(), value.id()],
        };
        let list = layout.metadata_node(arguments.clone())?;
        let wrapper = layout.metadata_as_value(list)?;
        assert!(matches!(
            inst.erase_from_parent(&mut layout),
            Err(IrError::InstructionStillUsed)
        ));
        assert_eq!(ir.resolve(value.id())?.num_uses()?, 2);

        layout.metadata_set(list, MetadataKind::Null)?;
        let (inst, cursor) = BlockCursor::at_start(cursor.into_block())
            .step()
            .expect("definition unchanged on refusal");
        inst.erase_from_parent(&mut layout)?;
        assert!(matches!(
            layout.metadata_set(list, arguments),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(ir.metadata_get(list), Some(MetadataKind::Null)));
        assert_eq!(layout.metadata_as_value(list)?, wrapper);
        IrBuilder::at_end(&mut layout, cursor.into_block())?.ret_void()?;
        module.verify().map(|_| ())
    }

    /// An erased instruction retains its opcode and earlier attachment
    /// snapshots. A fresh query must refuse the retired identity.
    #[test]
    fn retired_instruction_refuses_a_fresh_attachment_snapshot() -> IrResult<()> {
        use crate::iter::BlockCursor;

        let mut module = Module::dynamic("retired-attachment")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let function = layout
            .globals()
            .add_typed_function::<(), (i32,), _>("f", Linkage::External)?;
        let function = ir.resolve(function)?;
        let (param,) = function.params();
        let entry = function.append_basic_block(&mut layout, "entry")?;
        let builder = crate::IrBuilder::at_end(&mut layout, entry)?;
        let _ = builder.int_add(param, 1_i32, "temporary")?;
        let (inst, cursor) = BlockCursor::at_start(builder.into_insert_block())
            .step()
            .expect("definition");
        let view = inst.as_view();
        let node = layout.metadata_tuple([])?;
        let kind = MetadataAttachmentKind::Custom("test".into());
        layout.set_instruction_metadata(view.to_erased().id(), kind.clone(), node)?;
        let historic = view.metadata()?;
        let earlier_records = view.debug_records()?;

        inst.erase_from_parent(&mut layout)?;
        assert_eq!(historic.get(&kind), Some(node));
        assert_eq!(view.opcode(), Opcode::Add);
        assert!(matches!(view.metadata(), Err(IrError::ErasedValueId)));
        assert!(matches!(view.debug_records(), Err(IrError::ErasedValueId)));
        assert_eq!(earlier_records.len(), 0);
        crate::IrBuilder::at_end(&mut layout, cursor.into_block())?.ret_void()?;
        module.verify().map(|_| ())
    }

    /// LLVM Value::doRAUW, ValueAsMetadata::handleRAUW and
    /// DIArgList::handleChangedOperand. A retained llvmkit constant ID
    /// cannot restore a retired reference through a second attachment.
    #[test]
    fn metadata_and_globals_follow_rebuilt_constants() -> IrResult<()> {
        for replacement in [0_i32, 7] {
            let mut module = Module::dynamic("retired")?;
            let mut layout = module.layout_token();
            let ir = layout.module();
            let ty = ir.i32_type();
            let pending = layout
                .constants()
                .forward_ref_value_placeholder(ty.as_type())?;
            let retained = ir
                .array_type_n::<i32, 2>()
                .const_array(
                    layout.constants(),
                    [pending.as_constant(), pending.as_constant()],
                )?
                .as_constant();
            let old = retained.as_erased().id();
            let node = layout.metadata_constant(retained)?;
            let args = layout.metadata_node(MetadataKind::ArgList {
                arguments: vec![old, old],
            })?;
            let table = layout.globals().add_global("table", retained)?;
            pending.replace_all_uses_with(&mut layout, ty.const_int(replacement).as_erased())?;

            let live = ir
                .resolve(table)?
                .initializer()?
                .expect("rewritten initializer")
                .as_erased();
            assert_ne!(live.id(), old);
            assert!(matches!(ir.resolve(old), Err(IrError::ErasedValueId)));
            assert!(matches!(
                retained.as_erased().users(),
                Err(IrError::ErasedValueId)
            ));
            assert!(matches!(
                retained.as_erased().num_uses(),
                Err(IrError::ErasedValueId)
            ));
            assert!(matches!(
                layout.metadata_set(node, MetadataKind::Constant(old)),
                Err(IrError::ErasedValueId)
            ));
            assert!(matches!(
                layout
                    .globals()
                    .edit_global(table)?
                    .set_initializer(retained),
                Err(IrError::ErasedValueId)
            ));
            assert!(
                matches!(ir.metadata_get(node), Some(MetadataKind::Constant(id)) if id == live.id())
            );
            assert!(matches!(
                ir.metadata_get(args),
                Some(MetadataKind::ArgList { arguments }) if arguments == [live.id(), live.id()]
            ));
            assert_eq!(live.num_uses()?, 4);
            layout.metadata_set(args, MetadataKind::Null)?;
            layout.metadata_set(node, MetadataKind::Null)?;
            assert!(live.has_one_use()?);
            layout.globals().edit_global(table)?.clear_initializer()?;
            assert!(!live.has_uses()?);
        }
        Ok(())
    }

    /// llvmkit-specific. MDString::get and MetadataAsValue::get can reuse
    /// existing slots at exhaustion. A miss or an operand replacement must
    /// leave every old reverse use, cache entry and arena length intact.
    #[test]
    fn metadata_exhaustion_preserves_slots_and_reverse_uses() -> IrResult<()> {
        let mut owner = Module::dynamic("exhausted")?;
        let mut layout = owner.layout_token();
        let ir = layout.module();
        let core = ir.core_ref();
        let value = ir.i32_type().const_int(7u32).as_erased();
        let old = layout.metadata_node(MetadataKind::ArgList {
            arguments: vec![value.id(), value.id()],
        })?;
        let text = layout.metadata_string("cached")?;
        let wrapper = layout.metadata_as_value(text)?;
        core.edit_revision.set(u64::MAX - 1);
        let empty = layout.metadata_reserve()?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        let nodes = core.metadata.borrow().len();
        let values = core.context().value_count();
        assert_eq!(layout.metadata_string("cached")?, text);
        assert_eq!(layout.metadata_as_value(text)?, wrapper);
        assert_eq!(layout.metadata_node(MetadataKind::Ref(old))?, old);
        assert!(matches!(
            layout.metadata_reserve(),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            layout.metadata_string("refused"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            layout.metadata_as_value(empty),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            layout.metadata_set(old, MetadataKind::Null),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            layout.metadata_node(MetadataKind::Constant(value.id())),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(core.metadata.borrow().len(), nodes);
        assert_eq!(core.context().value_count(), values);
        assert_eq!(value.num_uses()?, 2);
        core.require_coherent()
    }

    /// llvmkit-specific. UpgradeTBAANode creates a scalar descriptor,
    /// the zero offset, and a struct path before switching the attachment.
    /// All must fit in the one remaining revision.
    #[test]
    fn tbaa_upgrade_publishes_the_complete_attachment() -> IrResult<()> {
        use crate::{IrBuilder, MetadataAttachmentKind, auto_upgrade};
        let mut module = Module::dynamic("tbaa")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let ty = ir.function_type(ir.i8_type(), [ir.ptr_type_in::<0>().as_type()])?;
        let function = layout
            .globals()
            .add_function_dyn("f", ty, Linkage::External)?;
        let function = ir.resolve(function)?;
        let ptr: crate::PointerValue<'_, crate::SpaceDyn, _> = function.param(0)?.try_into()?;
        let entry = function.append_basic_block(&mut layout, "entry")?;
        let builder = IrBuilder::at_end(&mut layout, entry)?;
        let loaded = builder.int_load::<i8, _, _>(ptr, "value")?;
        let instruction = builder.resolve(loaded)?.as_erased().id();
        builder.ret(loaded)?;
        let name = layout.metadata_string("int")?;
        let parent = layout.metadata_tuple([])?;
        let flag = layout.metadata_constant(ir.i64_type().const_int(1u64))?;
        let tag = layout.metadata_tuple([name, parent, flag])?;
        let mut foreign = Module::dynamic("foreign")?;
        let foreign_tag = foreign.layout_token().metadata_tuple([])?;
        assert!(matches!(
            auto_upgrade::upgrade_tbaa_node(&mut layout, foreign_tag),
            Err(IrError::ForeignMetadataId)
        ));
        layout.set_instruction_metadata(instruction, MetadataAttachmentKind::Tbaa, tag)?;
        let zero = ir.i64_type().const_zero().as_erased();
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        auto_upgrade::upgrade_tbaa_attachment(&mut layout, instruction)?;
        let changed = crate::InstructionView::try_from(ir.resolve(instruction)?)?
            .metadata()?
            .get(&MetadataAttachmentKind::Tbaa)
            .unwrap();
        assert_ne!(changed, tag);
        assert!(zero.has_one_use()?);
        assert_eq!(core.edit_revision.get(), u64::MAX);
        auto_upgrade::upgrade_tbaa_attachment(&mut layout, instruction)?;
        assert!(matches!(
            auto_upgrade::upgrade_tbaa_node(&mut layout, tag),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(zero.has_one_use()?);
        core.require_coherent()
    }

    /// llvmkit-specific interruption of ValueAsMetadata replacement after
    /// unlinking the old edges but before registering the new operand.
    #[test]
    fn interrupted_metadata_replacement_stops_cached_and_fresh_writes() -> IrResult<()> {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        let mut owner = Module::dynamic("interrupted")?;
        let mut layout = owner.layout_token();
        let ir = layout.module();
        let old = ir.i32_type().const_int(1u32).as_erased();
        let new = ir.i32_type().const_int(2u32).as_erased();
        let id = layout.metadata_node(MetadataKind::Constant(old.id()))?;
        let text = layout.metadata_string("cached")?;
        let _wrapper = layout.metadata_as_value(text)?;
        let function = layout
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let function = ir.resolve(function.as_function())?;
        let block = function.append_basic_block(&mut layout, "entry")?;
        let (_, instruction) = crate::IrBuilder::at_end(&mut layout, block)?.ret_void()?;
        let kind = MetadataAttachmentKind::Custom("test".into());
        layout.set_instruction_metadata(instruction.to_erased().id(), kind.clone(), id)?;
        let historic = instruction.metadata()?;
        let earlier_records = instruction.debug_records()?;
        assert!(function.metadata()?.is_empty());
        let slot = new.slot_trusting_same_module();
        let held = ir.core_ref().context().use_list_of(slot).borrow();
        let result = catch_unwind(AssertUnwindSafe(|| {
            layout.metadata_set(id, MetadataKind::Constant(new.id()))
        }));
        drop(held);
        assert!(result.is_err());
        assert_eq!(old.stored_use_count(), 0);
        assert!(matches!(old.num_uses(), Err(IrError::MutationInterrupted)));
        assert_eq!(historic.get(&kind), Some(id));
        // A fresh snapshot cannot use the attachment even when the value
        // inside its node was the only part rewritten before interruption.
        assert!(matches!(
            instruction.metadata(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            instruction.debug_records(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            function.metadata(),
            Err(IrError::MutationInterrupted)
        ));
        assert_eq!(earlier_records.len(), 0);
        assert!(matches!(
            layout.metadata_string("cached"),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            layout.metadata_as_value(text),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            layout.metadata_reserve(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(owner.verify(), Err(IrError::MutationInterrupted)));
        Ok(())
    }

    /// llvmkit-specific. Verifier::visitMDNode and visitDIArgList must
    /// observe a changed leaf through a specialized field list and a cycle.
    /// Defining a forward slot keeps the wrapper's identity.
    #[test]
    fn metadata_replacement_rechecks_cyclic_field_lists() -> IrResult<()> {
        let mut owner = Module::dynamic("nested")?;
        let mut layout = owner.layout_token();
        let ir = layout.module();
        let function = layout
            .globals()
            .add_typed_function::<(), (i32,), _>("f", Linkage::External)?;
        let (local,) = ir.resolve(function)?.params();
        let root = layout.metadata_reserve()?;
        let leaf = layout.metadata_reserve()?;
        let wrapper = layout.metadata_as_value(root)?;
        let fields = SpecializedMetadataNode::new(SpecializedMetadataKind::GenericDiNode)
            .field(MetadataField::new("tag", MetadataFieldValue::Integer(1)))
            .field(MetadataField::new(
                "operands",
                MetadataFieldValue::MetadataList(vec![root, leaf]),
            ));
        let node = layout.metadata_specialized(fields)?;
        layout.metadata_set(root, MetadataKind::Ref(node))?;
        let list = layout.get_or_insert_named_metadata("nested")?;
        layout.named_metadata_add_operand(list, root)?;
        assert_eq!(wrapper, layout.metadata_as_value(root)?);
        ir.verify_borrowed()?;

        layout.metadata_set(
            leaf,
            MetadataKind::ArgList {
                arguments: vec![local.as_erased().id()],
            },
        )?;
        assert!(matches!(
            ir.verify_borrowed(),
            Err(IrError::VerifierFailure {
                rule: VerifierRule::ForeignFunctionOperand,
                ..
            })
        ));
        assert!(local.as_erased().has_one_use()?);
        layout.metadata_set(leaf, MetadataKind::Null)?;
        assert!(!local.as_erased().has_uses()?);
        owner.verify().map(|_| ())
    }
}
