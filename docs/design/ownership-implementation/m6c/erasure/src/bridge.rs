//! Migration adapter. Only this layer knows the old universal representation.
//! Production would project directly from the registered cells.
use llvmkit_ir::{
    BlockId, Branded, Capability, Classified, Dyn, GlobalVariable, InstructionView, IrResult,
    ModuleBrand, ModuleView, OperandRole, PointerValue, ReadOnly, Space, Use, ValueCategory,
    ValueId,
};

/// Equality and hashing only. No ViewIn, conversions, or lookup.
#[derive(Branded)]
pub struct Identity<B: ModuleBrand> {
    raw: ValueId<B>,
}

/// Captured from an instruction only. A later observation still needs its owner.
#[derive(Branded)]
pub struct InstructionId<B: ModuleBrand> {
    raw: ValueId<B>,
}

pub fn instruction_id<B: ModuleBrand, C: Capability>(
    i: InstructionView<'_, B, C>,
) -> InstructionId<B> {
    InstructionId {
        raw: i.to_erased().id(),
    }
}

impl<B: ModuleBrand> InstructionId<B> {
    pub fn key(self) -> Identity<B> {
        Identity { raw: self.raw }
    }

    pub fn observe(self, owner: ModuleView<'_, B>) -> IrResult<InstructionView<'_, B, ReadOnly>> {
        owner.resolve(self.raw)?.try_into()
    }
}

pub fn global_direct<B: ModuleBrand>(
    g: GlobalVariable<'_, B>,
) -> IrResult<PointerValue<'_, Space<0>, B>> {
    g.as_constant().as_erased().try_into()
}

/// A wrapped AS0 global reference for the migration example.
pub fn global_address<B: ModuleBrand>(
    g: GlobalVariable<'_, B>,
) -> IrResult<PointerValue<'_, Space<0>, B>> {
    g.as_global_constant_ptr().as_erased().try_into()
}

pub struct Occurrence<'m, B: ModuleBrand, C: Capability> {
    source: Use<'m, B, C>,
}

pub fn edges<'m, B: ModuleBrand, C: Capability>(
    user: Classified<'m, B, C>,
) -> IrResult<impl DoubleEndedIterator<Item = Occurrence<'m, B, C>>> {
    Ok(user
        .operand_occurrences()?
        .map(|source| Occurrence { source }))
}

impl<'m, B: ModuleBrand, C: Capability> Occurrence<'m, B, C> {
    pub fn role(&self) -> OperandRole<BlockId<Dyn, B>> {
        self.source.role()
    }
    pub fn operand_key(&self) -> Identity<B> {
        Identity {
            raw: self.source.operand_id(),
        }
    }
    pub fn resolved_key(&self) -> Identity<B> {
        Identity {
            raw: self.source.erased_operand().resolve_global_reference().id(),
        }
    }
    pub fn user(&self) -> IrResult<InstructionView<'m, B, C>> {
        self.source.user().try_into()
    }
    pub fn definition(&self) -> Option<InstructionId<B>> {
        let value = self.source.erased_operand().resolve_global_reference();
        (value.category() == ValueCategory::Instruction).then(|| InstructionId { raw: value.id() })
    }
    pub fn instruction_users(
        &self,
    ) -> IrResult<impl DoubleEndedIterator<Item = InstructionView<'m, B, C>>> {
        self.source.erased_operand().users()
    }
    pub fn global_variable(&self) -> IrResult<Option<GlobalVariable<'m, B, C>>> {
        let value = self.source.erased_operand().resolve_global_reference();
        if value.category() == ValueCategory::GlobalVariable {
            value.try_into().map(Some)
        } else {
            Ok(None)
        }
    }
}
