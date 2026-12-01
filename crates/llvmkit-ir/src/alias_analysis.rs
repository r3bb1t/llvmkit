//! Function-scoped alias and ModRef queries from LLVM's `Analysis/AliasAnalysis.h`.

use core::fmt;

use super::atomic_ordering::AtomicOrdering::{Monotonic, NotAtomic, Unordered};
use super::basic_alias_analysis;
use super::error::{BlockError, IrError, IrResult};
use super::instruction::Classified::{Inst, Term};
use super::instruction::InstructionKind::{AtomicCmpXchg, AtomicRmw, Call, Load, Store, VaArg};
use super::instruction::TerminatorKind::{CallBr, Invoke};
use super::memory_location::{MemoryInstruction, MemoryLocation, VerifiedRead};
use super::module::ModuleBrand;
use super::pass_context::FunctionView;
use super::value_id::FunctionId;
use super::{AddrSpace, Branded, Dyn, ModRefInfo, SpaceDyn};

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
/// Use [`Self::without_providers`] for LLVM's empty provider chain, or
/// [`Self::with_basic_aa`] for the implemented BasicAA rules.
#[derive(Branded)]
pub struct AAResults<'read, B: ModuleBrand> {
    function: FunctionView<'read, B>,
    provider: Provider,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Provider {
    None,
    BasicAa,
}

impl<'read, B: ModuleBrand> AAResults<'read, B> {
    /// Open an AA query with no providers for the selected function.
    ///
    /// Returns [`IrError::ForeignValueId`] for a function ID from another module.
    pub fn without_providers(
        read: &VerifiedRead<'read, B>,
        function: FunctionId<Dyn, B>,
    ) -> IrResult<Self> {
        Self::new(read, function, Provider::None)
    }

    /// Open the non-recursive BasicAA queries for this verified function.
    ///
    /// Uses the root LLVM query's same-iteration policy. It can prove empty
    /// accesses disjoint, handle undef or poison, and recognize the same
    /// address after stripping pointer casts and zero offsets. It also checks
    /// null validity, distinct identified objects, and arguments against
    /// identified function-local objects. Unproven pairs return
    /// [`AliasResult::May`]. Location-dependent call queries remain conservative.
    ///
    /// Returns [`IrError::ForeignValueId`] for a function ID from another module.
    pub fn with_basic_aa(
        read: &VerifiedRead<'read, B>,
        function: FunctionId<Dyn, B>,
    ) -> IrResult<Self> {
        Self::new(read, function, Provider::BasicAa)
    }

    fn new(
        read: &VerifiedRead<'read, B>,
        function: FunctionId<Dyn, B>,
        provider: Provider,
    ) -> IrResult<Self> {
        let function = read
            .module()
            .try_view(function)
            .ok_or(IrError::ForeignValueId)?;
        Ok(Self {
            function: FunctionView::from(function),
            provider,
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
        match self.provider {
            Provider::None => Ok(AliasResult::May),
            Provider::BasicAa => basic_alias_analysis::alias(self.function, left, right),
        }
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
        self.instruction_mod_ref(instruction, Some(location))
    }

    /// Query what the instruction may read or write anywhere.
    ///
    /// For LLVM's empty AA chain, calls use the unknown effect bound. Use
    /// [`MemoryInstruction::call_effects`] to read the effective IR attributes.
    ///
    /// Returns an error if the instruction belongs to another function or module.
    pub fn mod_ref(&self, instruction: &MemoryInstruction<'read, B>) -> IrResult<ModRefInfo> {
        self.admit(instruction.function())?;
        self.instruction_mod_ref::<SpaceDyn>(instruction, None)
    }

    // AAResults::getModRefInfo for one instruction. Check atomic ordering
    // before comparing locations. The unported provider masks remain ModRef.
    fn instruction_mod_ref<A: AddrSpace>(
        &self,
        access: &MemoryInstruction<'read, B>,
        location: Option<&MemoryLocation<'read, A, B>>,
    ) -> IrResult<ModRefInfo> {
        let instruction = access.instruction();
        let effects = match instruction.classify() {
            Inst(Load(load)) if matches!(load.ordering(), NotAtomic | Unordered) => ModRefInfo::Ref,
            Inst(Store(store)) if matches!(store.ordering(), NotAtomic | Unordered) => {
                ModRefInfo::Mod
            }
            Inst(VaArg(_)) => ModRefInfo::ModRef,
            Inst(AtomicCmpXchg(exchange))
                if matches!(
                    exchange.success_ordering(),
                    NotAtomic | Unordered | Monotonic
                ) =>
            {
                ModRefInfo::ModRef
            }
            Inst(AtomicRmw(rmw)) if matches!(rmw.ordering(), NotAtomic | Unordered | Monotonic) => {
                ModRefInfo::ModRef
            }
            Inst(Load(_) | Store(_) | Call(_)) | Term(Invoke(_) | CallBr(_)) => {
                return Ok(ModRefInfo::ModRef);
            }
            _ => return Ok(access.effects()),
        };
        if self.provider == Provider::BasicAa
            && let Some(location) = location
            && let Some(observed) = access.single_access_location()
            && basic_alias_analysis::alias(self.function, &observed, location)? == AliasResult::No
        {
            return Ok(ModRefInfo::NoModRef);
        }
        Ok(effects)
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
