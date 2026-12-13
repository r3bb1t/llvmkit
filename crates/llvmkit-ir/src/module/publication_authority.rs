//! Only a writer or active editing scope can start a semantic write.
//! The proof borrows its source. An armed guard independently keeps the
//! owner unavailable until completion, including during unwind.

use super::{Cell, IrResult, LayoutToken, ModuleBrand, ModuleCore, PassVerification};
use crate::ir_builder::{BuilderPositionState, IrBuilder, Open, SsaCursor};
use crate::layout_token::{BodyOperands, ConstantWriter, ForwardBlocks};
use crate::pass_context::{FnPatch, FnReshape, Globals, ModuleEditor};
use crate::{FunctionAnalysisList, IrBuilderFolder, ReturnMarker};
use core::marker::PhantomData;

#[derive(Clone, Copy)]
pub(crate) struct PublicationAuthority<'loan, 'ctx> {
    owner: &'ctx ModuleCore,
    loan: PhantomData<&'loan ()>,
    // Propagate a function editor's scope through callbacks that
    // delegate to a nested schema.
    can_define_schemas: bool,
}

impl core::fmt::Debug for PublicationAuthority<'_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("PublicationAuthority")
            .field(&self.owner.id())
            .finish()
    }
}

/// Only a completed edit may clear interruption. The private field also
/// prevents storage code from manufacturing an armed guard from a reader.
#[must_use = "complete the edit after its storage is coherent"]
pub(crate) struct PendingSemanticEdit<'owner>(&'owner ModuleCore);

impl PendingSemanticEdit<'_> {
    pub(crate) fn core(&self) -> &ModuleCore {
        self.0
    }

    pub(crate) fn complete(self) {
        self.0.verification_state.set(PassVerification::Required);
    }
}

impl<'ctx> PublicationAuthority<'_, 'ctx> {
    #[inline]
    pub(crate) fn can_define_schemas(self) -> bool {
        self.can_define_schemas
    }

    #[inline]
    pub(crate) fn core(self) -> &'ctx ModuleCore {
        self.owner
    }

    #[inline]
    pub(crate) fn begin_semantic_edit(self) -> IrResult<PendingSemanticEdit<'ctx>> {
        self.begin_publication(None).map_err(Into::into)
    }

    /// Coalesce only the first-write charge. Even when a previous edit has
    /// spent the last revision, arm interruption for every subsequent write.
    pub(crate) fn begin_publication(
        self,
        writer: Option<&Cell<u64>>,
    ) -> Result<PendingSemanticEdit<'ctx>, crate::PublicationError> {
        let owner = self.owner;
        owner.require_publishable()?;
        let current = owner.edit_revision.get();
        if current == 0
            || owner.revision_observed.get()
            || writer.is_none_or(|last| last.get() != current)
        {
            let next = current
                .checked_add(1)
                .ok_or(crate::PublicationError::RevisionExhausted)?;
            owner.edit_revision.set(next);
            owner.revision_observed.set(false);
            if let Some(last) = writer {
                last.set(next);
            }
        }
        owner.verification_state.set(PassVerification::Interrupted);
        Ok(PendingSemanticEdit(owner))
    }
}

// No projection from Module, ModuleRef, ModuleView, a value or an ID.
// Bind each lifetime to the writer loan in the method signature.
macro_rules! project_authority {
    ($ctx:lifetime, $this:ident, $owner:expr, $schemas:expr) => {
        #[inline]
        pub(crate) fn publication_authority(&$this) -> PublicationAuthority<'_, $ctx> {
            PublicationAuthority { owner: $owner, loan: PhantomData, can_define_schemas: $schemas }
        }
    };
}

impl<'ctx, B: ModuleBrand> LayoutToken<'ctx, B> {
    project_authority!('ctx, self, self.module().core_ref(), true);
}
impl<'ctx, B: ModuleBrand> ModuleEditor<'ctx, B> {
    project_authority!('ctx, self, self.module_mut().core_ref(), true);
}
impl<'ctx, B: ModuleBrand> BodyOperands<'ctx, B> {
    project_authority!('ctx, self, self.module().core_ref(), false);
}
impl<'ctx, B: ModuleBrand> ConstantWriter<'_, 'ctx, B> {
    project_authority!('ctx, self, self.publication_owner(), false);
}
impl<'ctx, B: ModuleBrand, R: ReturnMarker> ForwardBlocks<'_, 'ctx, B, R> {
    project_authority!('ctx, self, self.publication_owner(), false);
}
impl<'ctx, B: ModuleBrand> Globals<'_, 'ctx, B> {
    project_authority!('ctx, self, self.module().module(), true);
}
impl<'ctx, B, F, S, R> IrBuilder<'_, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: BuilderPositionState,
    R: ReturnMarker,
{
    project_authority!('ctx, self, self.mutable_ref().module(), S::CAN_DEFINE_SCHEMAS);
}
impl<'ctx> Open<'ctx> {
    project_authority!('ctx, self, self.publication_owner(), false);
}
impl<'ctx, B, F, R> SsaCursor<'_, 'ctx, B, F, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    R: ReturnMarker,
{
    project_authority!('ctx, self, self.module().core_ref(), false);
}
impl<'m, 'r, 'ctx, B, R> FnPatch<'m, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm + 'r,
{
    project_authority!('m, self, self.module_mut().core_ref(), false);
}
impl<'m, 'r, 'ctx, B, R> FnReshape<'m, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm + 'r,
{
    project_authority!('m, self, self.module().core, false);
}

// Fault injection and malformed-verifier fixtures intentionally bypass
// exclusivity. Production builds must have no such constructor.
#[cfg(test)]
impl ModuleCore {
    pub(crate) fn begin_semantic_edit(&self) -> IrResult<PendingSemanticEdit<'_>> {
        PublicationAuthority {
            owner: self,
            loan: PhantomData,
            can_define_schemas: false,
        }
        .begin_semantic_edit()
    }
    pub(crate) fn begin_publication(
        &self,
        writer: Option<&Cell<u64>>,
    ) -> Result<PendingSemanticEdit<'_>, crate::PublicationError> {
        PublicationAuthority {
            owner: self,
            loan: PhantomData,
            can_define_schemas: false,
        }
        .begin_publication(writer)
    }
}
