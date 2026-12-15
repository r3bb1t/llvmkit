//! Function-scoped alias and ModRef queries from LLVM's `Analysis/AliasAnalysis.h`.

use core::fmt;

use super::basic_alias_analysis;
use super::globals_mod_ref::{GlobalsModRef, GlobalsModRefRead};
use super::memory_location::{MemoryInstruction, MemoryLocation, VerifiedRead};
use crate::error::{BlockError, IrResult};
use crate::instruction::Classified::{Inst, Term};
use crate::instruction::InstructionKind::{AtomicCmpXchg, AtomicRmw, Call, Load, Store, VaArg};
use crate::instruction::TerminatorKind::{CallBr, Invoke};
use crate::module::ModuleBrand;
use crate::pass_context::FunctionView;
use crate::pass_manager::analysis_manager::{
    FunctionAnalysis, FunctionAnalysisQueries, FunctionAnalysisResult, FunctionAnalysisVacancy,
    PrefetchableAnalysis,
};
use crate::value_id::FunctionId;
use crate::{AddrSpace, Branded, Dyn, InstructionView, ModRefInfo, ReadOnly, SpaceDyn};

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
/// Request this type as a function handler parameter, or open a standalone
/// query with [`Self::without_providers`] or [`Self::with_basic_aa`].
/// A typed module handler can compose its cached global effects with the
/// function query using [`Self::with_globals_mod_ref`].
#[derive(Branded)]
#[branded(Clone, Copy, Debug)]
pub struct AAResults<'read, B: ModuleBrand> {
    function: FunctionView<'read, B>,
    provider: Provider,
    globals: Option<&'read GlobalsModRef<B>>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Provider {
    None,
    BasicAa,
}

/// Function analysis that selects the current alias-analysis providers.
///
/// The manager stores the provider selection. Query views and answers are
/// created on demand during a verified read.
/// The default selects llvmkit's current BasicAA rules.
#[derive(Clone, Copy, Debug)]
pub struct AAManager {
    provider: Provider,
}

impl Default for AAManager {
    fn default() -> Self {
        Self {
            provider: Provider::BasicAa,
        }
    }
}

impl AAManager {
    /// Configure an empty provider chain before the manager's first AA request.
    pub fn without_providers() -> Self {
        Self {
            provider: Provider::None,
        }
    }
}

/// Cached provider selection for [`AAManager`]. Function handlers receive
/// a live [`AAResults`] instead.
pub struct AAConfiguration {
    provider: Provider,
}

impl<'ctx, B: ModuleBrand> FunctionAnalysis<'ctx, B> for AAManager {
    type Result = AAConfiguration;

    fn run<'v>(
        &self,
        _: FunctionView<'v, B>,
        _: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(AAConfiguration {
            provider: self.provider,
        })
    }
}

impl<'ctx, B: ModuleBrand> PrefetchableAnalysis<'ctx, B> for AAManager {
    fn register_default(vacancy: FunctionAnalysisVacancy<'_, 'ctx, B, Self>) {
        vacancy.insert(Self::default());
    }
}

impl<B: ModuleBrand> FunctionAnalysisResult<'_, B> for AAConfiguration {}

impl AAConfiguration {
    pub(crate) fn for_read<'read, B: ModuleBrand>(
        &self,
        read: &VerifiedRead<'read, B>,
        function: FunctionId<Dyn, B>,
    ) -> IrResult<AAResults<'read, B>> {
        AAResults::new(read, function, self.provider)
    }

    /// Use the function view already admitted by the pass driver.
    pub(crate) fn for_function<'read, B: ModuleBrand>(
        &self,
        function: FunctionView<'read, B>,
    ) -> IrResult<AAResults<'read, B>> {
        function.module().verify_for_pass()?;
        Ok(AAResults::from_function(function, self.provider))
    }
}

impl<'read, B: ModuleBrand> AAResults<'read, B> {
    pub(crate) fn function(&self) -> FunctionView<'read, B> {
        self.function
    }

    /// Open an AA query with no providers for the selected function.
    ///
    /// Returns [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) for a function ID from another module.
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
    /// identified function-local objects. Constant GEP chains with one base
    /// can distinguish fixed byte ranges. Unproven pairs return
    /// [`AliasResult::May`]. Location-dependent call queries remain conservative.
    ///
    /// Returns [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) for a function ID from another module.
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
        let function = read.module().resolve(function)?;
        Ok(Self::from_function(FunctionView::from(function), provider))
    }

    fn from_function(function: FunctionView<'read, B>, provider: Provider) -> Self {
        Self {
            function,
            provider,
            globals: None,
        }
    }

    /// Add GlobalsModRef to a function query during a typed module read.
    ///
    /// The function query borrows the module handler's cached analysis. Its
    /// lifetime ends before an edit phase can invalidate that analysis.
    ///
    /// # Errors
    /// Returns [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) for an analysis from another module.
    pub fn with_globals_mod_ref<'scope>(
        self,
        globals: &'scope GlobalsModRefRead<'_, B>,
    ) -> IrResult<AAResults<'scope, B>>
    where
        'read: 'scope,
    {
        let globals = globals.result();
        globals.check_module(self.function.module().id())?;
        Ok(AAResults {
            function: self.function,
            provider: self.provider,
            globals: Some(globals),
        })
    }

    /// Observe an attached instruction in this query's verified function.
    ///
    /// Returns an error for detached instructions and instructions in another
    /// function or module.
    pub fn memory_instruction(
        &self,
        instruction: InstructionView<'read, B, ReadOnly>,
    ) -> IrResult<MemoryInstruction<'read, B>> {
        let access =
            MemoryInstruction::admit_in_verified_module(self.function.module(), instruction)?;
        self.admit(access.function())?;
        Ok(access)
    }

    /// Instructions linked into this already verified function.
    pub(super) fn stored_instructions(
        &self,
    ) -> impl Iterator<Item = MemoryInstruction<'read, B>> + use<'read, B> {
        let function = self.function.id();
        self.function
            .stored_basic_blocks()
            .flat_map(|block| block.stored_instructions())
            .map(move |inst| MemoryInstruction::in_verified_function(function, inst))
    }

    // Both current providers give the top bound for call–call queries.
    pub(crate) fn call_mod_ref(
        &self,
        first: &MemoryInstruction<'read, B>,
        second: &MemoryInstruction<'read, B>,
    ) -> IrResult<ModRefInfo> {
        self.admit(first.function())?;
        self.admit(second.function())?;
        Ok(ModRefInfo::ModRef)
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
            Inst(Load(load))
                if matches!(
                    load.ordering(),
                    None | Some(crate::AtomicLoadOrdering::Unordered)
                ) =>
            {
                ModRefInfo::Ref
            }
            Inst(Store(store))
                if matches!(
                    store.ordering(),
                    None | Some(crate::AtomicStoreOrdering::Unordered)
                ) =>
            {
                ModRefInfo::Mod
            }
            Inst(VaArg(_)) => ModRefInfo::ModRef,
            Inst(AtomicCmpXchg(exchange))
                if exchange.success_ordering() == crate::CmpXchgSuccessOrdering::Monotonic =>
            {
                ModRefInfo::ModRef
            }
            Inst(AtomicRmw(rmw)) if rmw.ordering() == crate::AtomicRmwOrdering::Monotonic => {
                ModRefInfo::ModRef
            }
            Inst(Call(_)) | Term(Invoke(_) | CallBr(_)) => {
                // AAResults::getModRefInfo(Call, Loc) intersects providers'
                // bounds. BasicAA currently supplies the lattice top here.
                if let (Some(globals), Some(location)) = (self.globals, location) {
                    return Ok(globals
                        .call_mod_ref(access, location)?
                        .unwrap_or(ModRefInfo::ModRef));
                }
                return Ok(ModRefInfo::ModRef);
            }
            Inst(Load(_) | Store(_)) => {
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
        self.function.module().resolve(function)?;
        Err(BlockError::BlockNotInFunction.into())
    }
}
