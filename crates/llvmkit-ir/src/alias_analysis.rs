//! Function-scoped alias and ModRef queries from LLVM's `Analysis/AliasAnalysis.h`.

use core::fmt;

use super::atomic_ordering::AtomicOrdering::{NotAtomic, Unordered};
use super::error::{BlockError, IrError, IrResult};
use super::instruction::Classified::{Inst, Term};
use super::instruction::InstructionKind::{Call, Load, Store};
use super::instruction::TerminatorKind::{CallBr, Invoke};
use super::memory_location::{MemoryInstruction, MemoryLocation, VerifiedRead};
use super::module::ModuleBrand;
use super::pass_context::FunctionView;
use super::value_id::FunctionId;
use super::{AddrSpace, Branded, Dyn, ModRefInfo};

/// What an alias query proves about two memory locations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AliasResult {
    /// The locations do not overlap.
    No,
    /// The query cannot rule out overlap.
    May,
    /// The accesses overlap. Their starting addresses are not proven equal.
    Partial {
        /// Proven byte offset of the second start relative to the first.
        offset: Option<i32>,
    },
    /// The locations start at the same address. Their extents can differ.
    Must,
}

impl fmt::Display for AliasResult {
    // Keep the spellings of llvm::operator<<(raw_ostream &, AliasResult).
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::No => formatter.write_str("NoAlias"),
            Self::Must => formatter.write_str("MustAlias"),
            Self::May => formatter.write_str("MayAlias"),
            Self::Partial { offset } => {
                formatter.write_str("PartialAlias")?;
                if let Some(offset) = offset {
                    write!(formatter, " (off {offset})")?;
                }
                Ok(())
            }
        }
    }
}

/// Alias analysis for one function during a verified read.
///
/// The current configuration is LLVM's empty provider chain. Alias queries
/// answer [`AliasResult::May`]. ModRef still dispatches on the instruction
/// as in `AAResults::getModRefInfo`.
#[derive(Branded)]
pub struct AAResults<'read, B: ModuleBrand> {
    function: FunctionView<'read, B>,
}

impl<'read, B: ModuleBrand> AAResults<'read, B> {
    /// Open an AA query with no providers for the selected function.
    ///
    /// Returns [`IrError::ForeignValueId`] for a function ID from another module.
    pub fn without_providers(
        read: &VerifiedRead<'read, B>,
        function: FunctionId<Dyn, B>,
    ) -> IrResult<Self> {
        let function = read
            .module()
            .try_view(function)
            .ok_or(IrError::ForeignValueId)?;
        Ok(Self {
            function: FunctionView::from(function),
        })
    }

    /// Compare two observed memory locations in this function.
    ///
    /// Returns an error if either location belongs to another function or module.
    pub fn alias<A: AddrSpace, Other: AddrSpace>(
        &self,
        left: &MemoryLocation<'read, A, B>,
        right: &MemoryLocation<'read, Other, B>,
    ) -> IrResult<AliasResult> {
        self.admit(left.function())?;
        self.admit(right.function())?;
        // AAResults::alias starts at MayAlias and delegates to the providers.
        Ok(AliasResult::May)
    }

    /// Query what the instruction may read or write at the supplied location.
    ///
    /// Instruction ordering and volatility must also be checked before
    /// moving or removing an access.
    ///
    /// Returns an error if either operand belongs to another function or module.
    pub fn mod_ref_at<A: AddrSpace>(
        &self,
        instruction: &MemoryInstruction<'read, B>,
        location: &MemoryLocation<'read, A, B>,
    ) -> IrResult<ModRefInfo> {
        self.admit(instruction.function())?;
        self.admit(location.function())?;
        Ok(mod_ref_without_providers(instruction))
    }

    /// Query what the instruction may read or write anywhere.
    ///
    /// For LLVM's empty AA chain, calls use the unknown effect bound. Use
    /// [`MemoryInstruction::call_effects`] to read the effective IR attributes.
    ///
    /// Returns an error if the instruction belongs to another function or module.
    pub fn mod_ref(&self, instruction: &MemoryInstruction<'read, B>) -> IrResult<ModRefInfo> {
        self.admit(instruction.function())?;
        Ok(mod_ref_without_providers(instruction))
    }

    fn admit(&self, function: FunctionId<Dyn, B>) -> IrResult<()> {
        if self.function.id() == function {
            return Ok(());
        }
        if self.function.module().try_view(function).is_none() {
            return Err(IrError::ForeignValueId);
        }
        Err(BlockError::BlockNotInFunction.into())
    }
}

// Specialize AAResults::getModRefInfo for LLVM's empty provider chain.
// Alias and ModRef masks contribute no restrictions. Load/store AA
// overloads look at atomic ordering independently of volatility.
fn mod_ref_without_providers<B: ModuleBrand>(access: &MemoryInstruction<'_, B>) -> ModRefInfo {
    let instruction = access.instruction();
    match instruction.classify() {
        Inst(Load(load)) if matches!(load.ordering(), NotAtomic | Unordered) => ModRefInfo::Ref,
        Inst(Store(store)) if matches!(store.ordering(), NotAtomic | Unordered) => ModRefInfo::Mod,
        Inst(Load(_) | Store(_) | Call(_)) | Term(Invoke(_) | CallBr(_)) => ModRefInfo::ModRef,
        _ => access.effects(),
    }
}
