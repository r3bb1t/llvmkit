//! Integer/pointer known-bits queries over IR values.
//!
//! Mirrors the `computeKnownBits` slice of `llvm/lib/Analysis/ValueTracking.cpp`.

pub mod implied_conditions;
pub mod known_fp_class;
pub mod pointer_analysis;
pub mod select_pattern;
pub mod speculation;

use crate::Branded;
use crate::analysis::assumption_cache::{
    AssumptionCache, AssumptionSource, DomConditionCache, find_values_affected_by_condition,
    is_valid_assume_for_context,
};
use crate::analysis::value_tracking::pointer_analysis::strip_pointer_casts_same_representation;
use crate::analysis::value_tracking::speculation::program_undefined_for_value;
use crate::attributes::{AttrIndex, AttrKind, AttributeStored};
use crate::capability::{Capability, ReadOnly};
use crate::cmp_predicate::IntPredicate;
use crate::constant::{
    Constant, ConstantData, ConstantDataKind, ConstantExprData, ConstantExprFlags,
    ConstantExprOpcode, ConstantKind, Undefined, is_poison, null_pointer_address_space,
};
use crate::constant_fold::shufflevector_mask_from_constant;
use crate::constant_range::{
    ConstantRange, OverflowResult, PreferredRangeType, constant_ranges_from_metadata,
};
use crate::constants::{GepTypeCursor, constant_id_is_null_value};
use crate::data_layout::DataLayout;
use crate::dominators::{DominatorTree, DominatorTreeAnalysis};
use crate::fmf::FastMathFlags;
use crate::function::FunctionValue;
use crate::instr_types::{
    AddFlags, AllocaInstData, AshrFlags, BinaryOpData, BinaryOpcode, BranchKind, CallBaseParts,
    CallInstData, CastOpData, CastOpcode, CmpInstData, ExtractElementInstData, GepInstData,
    InsertElementInstData, LshrFlags, PhiData, SdivFlags, ShlFlags, ShuffleMaskElem,
    ShuffleVectorInstData, SubFlags, UdivFlags,
};
use crate::instruction::{InstructionData, InstructionKindData, InstructionView};
use crate::intrinsics::{IntrinsicId, IntrinsicSemantic, semantic_for_callee};
use crate::marker::{Dyn, ReturnMarker};
use crate::metadata::MetadataAttachmentKind;
use crate::module::{ModuleBrand, ModuleRef};
use crate::operator::fp_math_operator_flags;
use crate::pass_context::FunctionView;
use crate::pass_manager::analysis_manager::{
    AllAnalysesOnFunction, CfgAnalyses, FunctionAnalysis, FunctionAnalysisInvalidator,
    FunctionAnalysisQueries, FunctionAnalysisResult, FunctionAnalysisVacancy, PrefetchableAnalysis,
    PreservedAnalyses,
};
use crate::publication_cell::PublicationCell;
use crate::support::alignment::Align;
use crate::support::ap_int::Signedness;
// `Type::getScalarType` is ported once, at the slot layer, in `type.rs`;
// `scalar_type_slot` is an import, not a local definition.
use crate::analysis::vector_utils::{shuffle_demanded_elements, splat_value};
use crate::r#type::{
    ElementCount, Type, TypeData, TypeKind, TypeSlot, TypeSlotAccess, erase_type, scalar_type_slot,
};
use crate::value::{Value, ValueKindData, ValueSlot, ValueSlotAccess};
use crate::{ApInt, IrError, IrResult, KnownBits, ShiftAmountKnowledge};
use core::cell::RefCell;
use core::cmp::Ordering;
use core::marker::PhantomData;
use core::ops::Not;
use known_fp_class::enclosing_function_slot;
use std::collections::{HashMap, HashSet};

/// Default recursion limit. Mirrors LLVM's `MaxAnalysisRecursionDepth`.
pub const MAX_ANALYSIS_RECURSION_DEPTH: u32 = 6;

/// Function analysis that serves [`compute_known_bits`] queries.
///
/// Mirrors LLVM's new-PM analysis pattern around
/// `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBits`: the pass-manager
/// result owns the module data layout snapshot and reuses the per-result cache
/// across queries for the same function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct KnownBitsAnalysis;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct KnownBitsCacheKey {
    value: ValueSlot,
    context_instruction: Option<ValueSlot>,
    demanded_elements: Option<ApInt>,
    uses_instruction_info: bool,
}

impl KnownBitsCacheKey {
    #[inline]
    fn new<'a, 'ctx, B: ModuleBrand>(
        value: ValueSlot,
        query: &ValueTrackingQuery<'a, 'ctx, B>,
    ) -> Self {
        Self {
            value,
            context_instruction: query
                .context_instruction
                // boundary (F2): Task 27
                // The query's context instruction, keyed beside a caller's
                // value in a cache the query may share across calls.
                .map(|instruction| instruction.slot_trusting_same_module()),
            demanded_elements: query.demanded_elements.cloned(),
            uses_instruction_info: query.uses_instruction_info(),
        }
    }
}

type KnownBitsCacheStore = RefCell<HashMap<KnownBitsCacheKey, KnownBits>>;

enum QueryCache<'a> {
    Owned(KnownBitsCacheStore),
    Borrowed(&'a KnownBitsCacheStore),
}

impl<'a> QueryCache<'a> {
    #[inline]
    fn owned() -> Self {
        Self::Owned(RefCell::new(HashMap::new()))
    }

    #[inline]
    fn borrowed(cache: &'a KnownBitsCacheStore) -> Self {
        Self::Borrowed(cache)
    }

    #[inline]
    fn store(&self) -> &KnownBitsCacheStore {
        match self {
            Self::Owned(cache) => cache,
            Self::Borrowed(cache) => cache,
        }
    }
}

/// Cached result for [`KnownBitsAnalysis`].
#[derive(Debug)]
pub struct KnownBitsAnalysisResult {
    /// Shared with the module, so its struct-layout cache is the module's.
    data_layout: std::sync::Arc<DataLayout>,
    max_depth: u32,
    dominator_tree: Option<DominatorTree>,
    cache: KnownBitsCacheStore,
}

impl KnownBitsAnalysisResult {
    #[inline]
    pub fn query<'ctx, B: ModuleBrand + 'ctx>(&self) -> ValueTrackingQuery<'_, 'ctx, B> {
        let query = ValueTrackingQuery::new(&self.data_layout)
            .with_max_depth(self.max_depth)
            .with_shared_cache(&self.cache);
        if let Some(dominator_tree) = &self.dominator_tree {
            query.with_dominator_tree(dominator_tree)
        } else {
            query
        }
    }

    #[inline]
    pub fn compute_known_bits<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        value: Value<'ctx, B, C>,
    ) -> IrResult<KnownBits> {
        compute_known_bits(value, &self.query())
    }

    #[inline]
    pub fn is_known_non_zero<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        value: Value<'ctx, B, C>,
    ) -> IrResult<bool> {
        is_known_non_zero(value, &self.query())
    }

    #[inline]
    pub fn is_known_zero<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        value: Value<'ctx, B, C>,
    ) -> IrResult<bool> {
        is_known_zero(value, &self.query())
    }

    #[inline]
    pub fn is_known_one<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        value: Value<'ctx, B, C>,
        bit: u32,
    ) -> IrResult<bool> {
        is_known_one(value, bit, &self.query())
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysis<'ctx, B> for KnownBitsAnalysis {
    type Result = KnownBitsAnalysisResult;

    fn run<'v>(
        &self,
        function: FunctionView<'v, B>,
        queries: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        let dominator_tree = queries.cached_result::<DominatorTreeAnalysis>().cloned();
        Ok(KnownBitsAnalysisResult {
            data_layout: function.module().data_layout(),
            max_depth: MAX_ANALYSIS_RECURSION_DEPTH,
            dominator_tree,
            cache: RefCell::new(HashMap::new()),
        })
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> PrefetchableAnalysis<'ctx, B> for KnownBitsAnalysis {
    #[inline]
    fn register_default(vacancy: FunctionAnalysisVacancy<'_, 'ctx, B, Self>) {
        vacancy.insert(Self);
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysisResult<'ctx, B> for KnownBitsAnalysisResult {
    fn invalidate<'v>(
        &mut self,
        _function: FunctionView<'v, B>,
        pa: &PreservedAnalyses,
        _inv: &mut FunctionAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        let checker = pa.checker::<KnownBitsAnalysis>();
        if !(checker.preserved() || checker.preserved_set::<AllAnalysesOnFunction>()) {
            return Ok(true);
        }
        if self.dominator_tree.is_some() {
            let dom_checker = pa.checker::<DominatorTreeAnalysis>();
            return Ok(!(dom_checker.preserved()
                || dom_checker.preserved_set::<AllAnalysesOnFunction>()
                || dom_checker.preserved_set::<CfgAnalyses>()));
        }
        Ok(false)
    }
}

/// Per-query state for known-bits computations.
///
/// The query only reads the handles it is given, so it keeps them at
/// [`ReadOnly`] whatever capability they arrive at: a query serves values of
/// either capability, and a value an entry point hands back keeps the
/// capability of the value it was asked about, never the context's.
pub struct ValueTrackingQuery<'a, 'ctx, B: ModuleBrand> {
    data_layout: &'a DataLayout,
    max_depth: u32,
    dominator_tree: Option<&'a DominatorTree>,
    context_instruction: Option<Value<'ctx, B, ReadOnly>>,
    demanded_elements: Option<&'a ApInt>,
    use_instr_info: bool,
    assumptions: Option<&'a AssumptionCache>,
    dominating_conditions: Option<&'a DomConditionCache>,
    condition_context: Option<&'a CondContext<'ctx, B>>,
    cache: QueryCache<'a>,
    _brand: PhantomData<(&'ctx (), B)>,
}

/// Prints the query's *configuration* — the knobs a caller set — not the
/// caches behind them. An `AssumptionCache` or a `DominatorTree` is a whole
/// function's worth of derived data; what a caller debugging a wrong answer
/// wants to see is which facts the query was allowed to use.
impl<B: ModuleBrand> core::fmt::Debug for ValueTrackingQuery<'_, '_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ValueTrackingQuery")
            .field("max_depth", &self.max_depth)
            .field("use_instr_info", &self.use_instr_info)
            .field("dominator_tree", &self.dominator_tree.is_some())
            .field("assumptions", &self.assumptions.is_some())
            .field(
                "dominating_conditions",
                &self.dominating_conditions.is_some(),
            )
            .field("condition_context", &self.condition_context.is_some())
            .field("demanded_elements", &self.demanded_elements)
            .field("context_instruction", &self.context_instruction)
            .finish()
    }
}

impl<'a, 'ctx, B: ModuleBrand + 'ctx> ValueTrackingQuery<'a, 'ctx, B> {
    #[inline]
    pub fn new(data_layout: &'a DataLayout) -> Self {
        Self {
            data_layout,
            max_depth: MAX_ANALYSIS_RECURSION_DEPTH,
            dominator_tree: None,
            context_instruction: None,
            demanded_elements: None,
            use_instr_info: true,
            assumptions: None,
            dominating_conditions: None,
            condition_context: None,
            cache: QueryCache::owned(),
            _brand: PhantomData,
        }
    }

    /// Let `@llvm.assume` calls refine the answers. Ports `SimplifyQuery::AC`.
    ///
    /// Only consulted together with a context instruction — an assumption is a
    /// fact at a *place*, and without one there is nowhere to check validity.
    #[inline]
    #[must_use]
    pub fn with_assumptions(mut self, assumptions: &'a AssumptionCache) -> Self {
        self.assumptions = Some(assumptions);
        self
    }

    /// Let dominating branch conditions refine the answers. Ports
    /// `SimplifyQuery::DC`.
    ///
    /// Only consulted together with a context instruction and a dominator tree.
    #[inline]
    #[must_use]
    pub fn with_dominating_conditions(mut self, conditions: &'a DomConditionCache) -> Self {
        self.dominating_conditions = Some(conditions);
        self
    }

    /// Assume `context`'s condition holds for the duration of the query. Ports
    /// `SimplifyQuery::CC`.
    #[inline]
    #[must_use]
    pub fn with_condition_context(mut self, context: &'a CondContext<'ctx, B>) -> Self {
        self.condition_context = Some(context);
        self
    }

    #[inline]
    #[must_use]
    pub fn with_max_depth(mut self, max_depth: u32) -> Self {
        self.max_depth = max_depth;
        self
    }

    #[inline]
    #[must_use]
    pub fn with_dominator_tree(mut self, dominator_tree: &'a DominatorTree) -> Self {
        self.dominator_tree = Some(dominator_tree);
        self
    }

    #[inline]
    #[must_use]
    pub fn with_context_instruction<C: Capability>(
        mut self,
        instruction: &InstructionView<'ctx, B, C>,
    ) -> Self {
        self.context_instruction = Some(instruction.to_erased().read_only());
        self
    }

    #[inline]
    #[must_use]
    pub fn with_demanded_elements(mut self, demanded_elements: &'a ApInt) -> Self {
        self.demanded_elements = Some(demanded_elements);
        self
    }

    #[inline]
    #[must_use]
    pub fn without_instruction_info(mut self) -> Self {
        self.use_instr_info = false;
        self
    }

    #[inline]
    #[must_use]
    pub fn with_instruction_info(mut self) -> Self {
        self.use_instr_info = true;
        self
    }

    #[inline]
    fn with_shared_cache(mut self, cache: &'a KnownBitsCacheStore) -> Self {
        self.cache = QueryCache::borrowed(cache);
        self
    }

    #[inline]
    pub(crate) fn with_temporary_demanded_elements<'b>(
        &'b self,
        demanded_elements: &'b ApInt,
    ) -> ValueTrackingQuery<'b, 'ctx, B> {
        ValueTrackingQuery {
            data_layout: self.data_layout,
            max_depth: self.max_depth,
            dominator_tree: self.dominator_tree,
            context_instruction: self.context_instruction,
            demanded_elements: Some(demanded_elements),
            use_instr_info: self.use_instr_info,
            assumptions: self.assumptions,
            dominating_conditions: self.dominating_conditions,
            condition_context: self.condition_context,
            cache: QueryCache::borrowed(self.cache()),
            _brand: PhantomData,
        }
    }

    #[inline]
    pub fn data_layout(&self) -> &DataLayout {
        self.data_layout
    }

    #[inline]
    pub fn max_depth(&self) -> u32 {
        self.max_depth
    }

    #[inline]
    pub fn dominator_tree(&self) -> Option<&DominatorTree> {
        self.dominator_tree
    }

    #[inline]
    pub fn context_instruction(&self) -> Option<Value<'ctx, B, ReadOnly>> {
        self.context_instruction
    }

    #[inline]
    pub fn demanded_elements(&self) -> Option<&ApInt> {
        self.demanded_elements
    }

    #[inline]
    pub fn uses_instruction_info(&self) -> bool {
        self.use_instr_info
    }

    /// The assumption cache, if one was attached.
    #[inline]
    pub fn assumptions(&self) -> Option<&AssumptionCache> {
        self.assumptions
    }

    /// The dominating-condition cache, if one was attached.
    #[inline]
    pub fn dominating_conditions(&self) -> Option<&DomConditionCache> {
        self.dominating_conditions
    }

    /// The injected condition, if one was attached.
    #[inline]
    pub fn condition_context(&self) -> Option<&CondContext<'ctx, B>> {
        self.condition_context
    }

    #[inline]
    fn cache(&self) -> &KnownBitsCacheStore {
        self.cache.store()
    }
}

/// Determine which bits of `value` are known zero/one.
pub fn compute_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<KnownBits> {
    compute_known_bits_at_depth(value, query, 0)
}

/// [`compute_known_bits`] entered at an explicit recursion depth.
///
/// Upstream's `computeKnownBits` takes `Depth` as a parameter, and a caller
/// already inside a depth-limited walk passes `Depth + 1` so the budget is
/// shared — `computeKnownFPClass`'s `case Instruction::BitCast:` arm is such a
/// caller. Only the depth is threaded: llvmkit's cycle set has no upstream
/// counterpart (upstream bounds recursion with the depth limit alone), so it
/// starts fresh here as it does at depth zero.
pub(crate) fn compute_known_bits_at_depth<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<KnownBits> {
    let mut stack = HashSet::new();
    compute_known_bits_inner(value, query, depth, &mut stack)
}

/// Return true when `value` is known non-zero.
///
/// Upstream's `llvm::isKnownNonZero` is a dedicated walk —
/// `isKnownNonZeroFromOperator`, a dominating-condition check, then the
/// `stripNullTest` tail. llvmkit answers the first two through
/// [`compute_known_bits`], which proves less on the shapes that walk special-
/// cases but never proves something false; only the last is spelled out here,
/// because no amount of known-bits reasoning reaches it.
pub fn is_known_non_zero<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    if compute_known_bits(value, query)?.is_non_zero() {
        return Ok(true);
    }
    // `f(X)` is zero exactly when `X` is, so the question transfers whole.
    // Upstream recurses at the same depth, which terminates because
    // `stripNullTest` only ever answers with an operand of an operand.
    match strip_null_test(value) {
        Some(stripped) => is_known_non_zero(stripped, query),
        None => Ok(false),
    }
}

/// Return true when `value` is known zero.
pub fn is_known_zero<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    Ok(compute_known_bits(value, query)?.is_zero())
}

/// Return true when `bit` of `value` is known one.
pub fn is_known_one<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    bit: u32,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    Ok(compute_known_bits(value, query)?.is_known_one(bit))
}

/// Compute known bits for an instruction/operator value, or unknown for non-operators.
pub fn known_bits_from_operator<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<KnownBits> {
    let mut stack = HashSet::new();
    // This is the second entry point that reaches a width without going through
    // `compute_known_bits_inner` — its non-instruction arm answers directly —
    // so it carries the same guard rather than inheriting one.
    let width = require_int_or_pointer_width(value, query.data_layout())?;
    match &value.data().kind {
        ValueKindData::Instruction(inst) => {
            compute_instruction_known_bits(value, inst, query, 0, &mut stack)
        }
        _ => Ok(KnownBits::unknown(width)),
    }
}

fn compute_known_bits_inner<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    // Upstream asserts the operand is integer-or-pointer at the head of
    // `computeKnownBits`, above its `m_APInt` fast path and above the depth
    // cutoff. Keep that order: below the fast path a float constant would
    // return before ever being checked, and below the cache lookup a value
    // memoized before this guard existed could still be handed back.
    let width = require_int_or_pointer_width(value, query.data_layout())?;
    // `if (!DemandedElts) { Known.resetAll(); return; }` — "No demanded elts,
    // better to assume we don't know anything." Upstream tests it first, ahead
    // of every constant arm, so a zero vector with no lane demanded is
    // unknown, not zero.
    // Read off the query without building the all-lanes default, which for
    // a long splat would be a lane-count-sized allocation.
    if let Some(ElementCount {
        min: lanes,
        scalable: false,
    }) = value.ty().data().element_count()
        && query
            .demanded_elements()
            .is_some_and(|demanded| demanded.bit_width() == lanes.get() && demanded.is_zero())
    {
        return Ok(KnownBits::unknown(width));
    }
    // Upstream's constant fast path runs *before* the recursion cutoff.
    // `computeKnownBits` answers `m_APInt` with `KnownBits::makeConstant`,
    // `ConstantPointerNull` / `ConstantAggregateZero` with `setAllZero` and
    // `UndefValue` with `resetAll`, returning from each; only afterwards does
    // `if (Depth == MaxAnalysisRecursionDepth) return;` gate the recursive
    // walk, under the comment "All recursive calls that increase depth must
    // come after this." A constant therefore reports its exact value at any
    // depth, and -- like upstream's early `return` -- never reaches
    // `computeKnownBitsFromContext`. The vector arms (`m_APInt` on a splat,
    // `ConstantDataVector`, `ConstantVector`) sit above the cutoff too, and
    // read their lanes without recursing (`vector_constant_known_bits`). A
    // `ConstantExpr` is not part of the fast path: it is an `Operator`, so it
    // goes through `computeKnownBitsFromOperator` below the cutoff.
    if let ValueKindData::Constant(constant) = &value.data().kind
        && let Some(known) = leaf_constant_known_bits(constant, width)
            .or_else(|| vector_constant_known_bits(value, constant, width, query))
    {
        return Ok(known);
    }
    // `if (const auto *A = dyn_cast<Argument>(V)) if (std::optional<ConstantRange>
    // Range = A->getRange()) Known = Range->toKnownBits();` — above the
    // cutoff, which upstream marks "All recursive calls that increase depth
    // must come after this.", so an argument's range answers at any depth.
    // `toKnownBits` of a range of another width would break `KnownBits`'
    // width invariant; the verifier refuses such a `range`, and here it adds
    // nothing.
    let argument_known = argument_range(value)
        .filter(|range| range.bit_width() == width)
        .map(|range| range.to_known_bits());
    // Upstream writes this as `Depth == MaxAnalysisRecursionDepth`, resting on
    // the `assert(Depth <= MaxAnalysisRecursionDepth)` above it. llvmkit takes
    // no runtime panics in production paths, so the assert and the equality
    // are folded into one comparison rather than dropped.
    if depth >= query.max_depth() {
        return Ok(argument_known.unwrap_or_else(|| KnownBits::unknown(width)));
    }
    if stack.contains(&value.slot_trusting_same_module()) {
        return Ok(KnownBits::unknown(width));
    }
    // boundary (F2): Task 27
    // A caller's value keyed into the query's cache, which a
    // `KnownBitsAnalysisResult` scopes to one function.
    let cache_key = KnownBitsCacheKey::new(value.slot_trusting_same_module(), query);
    if let Some(cached) = query.cache().borrow().get(&cache_key).cloned() {
        return Ok(cached);
    }

    stack.insert(value.slot_trusting_same_module());
    let known = match &value.data().kind {
        ValueKindData::Constant(c) => compute_constant_known_bits(value, c, query, depth, stack)?,
        ValueKindData::Instruction(inst) => {
            compute_instruction_known_bits(value, inst, query, depth, stack)?
        }
        // The argument's range, read above the cutoff.
        ValueKindData::Argument { .. } => {
            argument_known.unwrap_or_else(|| KnownBits::unknown(width))
        }
        ValueKindData::BasicBlock(_)
        | ValueKindData::Function(_)
        | ValueKindData::GlobalAlias(_)
        | ValueKindData::GlobalIfunc(_)
        | ValueKindData::GlobalVariable(_)
        | ValueKindData::MetadataAsValue(_)
        | ValueKindData::InlineAsm(_) => KnownBits::unknown(width),
    };
    stack.remove(&value.slot_trusting_same_module());

    // `computeKnownBitsFromContext` strictly refines what the operator walk
    // found, so upstream runs it after; the same order is kept here.
    let known = known_bits_from_context(value, known, query, depth);

    query.cache().borrow_mut().insert(cache_key, known.clone());
    Ok(known)
}

/// The non-recursive half of the constant arm: the scalar cases upstream's
/// `computeKnownBits` answers *above* its `Depth == MaxAnalysisRecursionDepth`
/// cutoff. The vector cases are [`vector_constant_known_bits`]; `None` here
/// for those and for the arms that are `Operator`s upstream and so sit below
/// it.
fn leaf_constant_known_bits(constant: &ConstantData, width: u32) -> Option<KnownBits> {
    Some(match constant {
        // `match(V, m_APInt(C))` -> `KnownBits::makeConstant(*C)`.
        ConstantData::Int(words) => KnownBits::from_ap_int(ApInt::from_words(width, words)),
        // `isa<ConstantPointerNull>(V) || isa<ConstantAggregateZero>(V)` ->
        // `Known.setAllZero()`. A vector zero has already matched `m_APInt`
        // through its splat upstream, with the same answer.
        ConstantData::PointerNull | ConstantData::AggregateZero => {
            KnownBits::from_ap_int(ApInt::zero(width))
        }
        // `isa<UndefValue>(V)` -> `Known.resetAll(); return;`. `PoisonValue`
        // derives from `UndefValue`, so it lands on the same arm.
        ConstantData::Undef | ConstantData::Poison => KnownBits::unknown(width),
        _ => return None,
    })
}

/// The vector arms of the constant fast path, which upstream's
/// `computeKnownBits` also answers above its `Depth ==
/// MaxAnalysisRecursionDepth` cutoff, in its order (its first test, `if
/// (!DemandedElts)`, is at the head of `compute_known_bits_inner`):
///
/// - `match(V, m_APInt(C))`, which matches a splat whose
///   `getSplatValue(/*AllowPoison=*/false)` is a `ConstantInt`, fixed or
///   scalable, stored or written out as a `shufflevector` expression, and
///   answers `KnownBits::makeConstant`;
/// - the `ConstantDataVector` and `ConstantVector` arms: the intersection of
///   the demanded lanes' values, a `poison` lane skipped (a
///   `ConstantDataVector` has none), and `resetAll` for a lane that is no
///   `ConstantInt`, or for a conflict.
///
/// A fixed splat of anything else is a `ConstantVector` whose lane is no
/// `ConstantInt`, so it answers `resetAll`. A scalable one is
/// `ConstantVector::getSplat`'s `shufflevector` expression, an `Operator`, so
/// it answers `None` here and is read below the cutoff, where that arm's
/// `getSplatValue` recurses into the element (`compute_constant_known_bits`).
/// `None` for anything else that is no vector constant of these shapes.
fn vector_constant_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    constant: &ConstantData,
    width: u32,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> Option<KnownBits> {
    // `dyn_cast<ConstantInt>` of a lane, read at the lane's own width, which
    // is `width`.
    let lane_value = |slot: ValueSlot| argument_constant(Some(value_from_slot(value, slot)));
    let elements = match constant {
        // `m_APInt`, or else the `ConstantVector` arm's `resetAll` for a fixed
        // splat, with no lane read but the one stored. A scalable splat of
        // anything else is upstream's `shufflevector` `Operator`, answered
        // below the cutoff (`compute_constant_known_bits`).
        ConstantData::Splat { element, .. } => {
            return match lane_value(*element) {
                Some(splat) => Some(KnownBits::from_ap_int(splat)),
                None if value.ty().kind() == TypeKind::ScalableVector => None,
                None => Some(KnownBits::unknown(width)),
            };
        }
        // `m_APInt` on a `shufflevector` splat expression, through the same
        // `getSplatValue`; any other expression is an `Operator`, below the
        // cutoff.
        ConstantData::Expr(_) => {
            let splat = Constant::try_from(value).ok()?.splat_value(false)?;
            return lane_value(splat.as_erased().slot_trusting_same_module())
                .map(KnownBits::from_ap_int);
        }
        ConstantData::Aggregate(elements) => elements,
        _ => return None,
    };
    // A list stores its lanes, so the demanded mask, one bit per lane, costs
    // no more than the list. A list is never all one value (that is a
    // splat), so `m_APInt` cannot match it.
    let demanded = demanded_elements_for(value, query);
    let mut known = KnownBits::unknown(width);
    known.set_all_conflict();
    for (lane, element) in elements.iter().enumerate() {
        if let Some(demanded) = &demanded
            && !u32::try_from(lane).is_ok_and(|lane| demanded.bit(lane))
        {
            continue;
        }
        if matches!(
            &value_from_slot(value, *element).data().kind,
            ValueKindData::Constant(ConstantData::Poison)
        ) {
            continue;
        }
        let Some(lane_bits) = lane_value(*element) else {
            return Some(KnownBits::unknown(width));
        };
        known = known.intersect_with(&KnownBits::from_ap_int(lane_bits));
    }
    Some(if known.has_conflict() {
        KnownBits::unknown(width)
    } else {
        known
    })
}

fn compute_constant_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    constant: &ConstantData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let width = value_bit_width(value, query.data_layout()).unwrap_or(0);
    // The fast-path arms (`m_APInt`, `ConstantPointerNull`, `UndefValue`, the
    // `ConstantDataVector` / `ConstantVector` arms) were answered by
    // `leaf_constant_known_bits` and `vector_constant_known_bits` above the
    // recursion cutoff in `compute_known_bits_inner`, this function's only
    // caller, exactly as upstream answers them above its `Depth ==
    // MaxAnalysisRecursionDepth` return; what reaches here is an `Operator`.
    Ok(match constant {
        ConstantData::Expr(expr) => {
            compute_constant_expr_known_bits(value, expr, query, depth, stack)?
        }
        // A scalable splat of anything but a `ConstantInt`: upstream's
        // `shufflevector` expression, whose `computeKnownBitsFromOperator`
        // arm opens `if (auto *Splat = getSplatValue(I)) {
        // computeKnownBits(Splat, Known, Q, Depth + 1); break; }`.
        ConstantData::Splat { element, .. } => {
            compute_known_bits_inner(value_from_slot(value, *element), query, depth + 1, stack)?
        }
        // Answered above, by `leaf_constant_known_bits` and
        // `vector_constant_known_bits`; listed so a new `ConstantData` variant
        // is a non-exhaustive-match error here rather than a silent `unknown`.
        ConstantData::Aggregate(_)
        | ConstantData::Int(_)
        | ConstantData::PointerNull
        | ConstantData::AggregateZero
        | ConstantData::Undef
        | ConstantData::Poison
        | ConstantData::Float(_)
        | ConstantData::GlobalValueRef { .. }
        | ConstantData::ForwardRefPlaceholder
        | ConstantData::GepOffset { .. }
        | ConstantData::SymbolDelta { .. }
        | ConstantData::SymbolDeltaPlus { .. }
        | ConstantData::BlockAddress { .. }
        | ConstantData::DsoLocalEquivalent { .. }
        | ConstantData::NoCfi { .. }
        | ConstantData::PtrAuth { .. }
        | ConstantData::TokenNone
        | ConstantData::TargetExtNone => KnownBits::unknown(width),
    })
}

fn compute_constant_expr_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    expr: &ConstantExprData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let width = value_bit_width(anchor, query.data_layout()).unwrap_or(0);
    let operand = |idx: usize| {
        expr.operands
            .get(idx)
            .copied()
            .map(|id| value_from_slot(anchor, id))
    };
    let Some(lhs) = operand(0) else {
        return Ok(KnownBits::unknown(width));
    };
    let lhs_bits = compute_known_bits_inner(lhs, query, depth + 1, stack)?;
    Ok(match expr.opcode {
        ConstantExprOpcode::Add => {
            if let Some(rhs) = operand(1) {
                KnownBits::add(
                    &lhs_bits,
                    &compute_known_bits_inner(rhs, query, depth + 1, stack)?,
                )
            } else {
                KnownBits::unknown(width)
            }
        }
        ConstantExprOpcode::Sub => {
            if let Some(rhs) = operand(1) {
                KnownBits::sub(
                    &lhs_bits,
                    &compute_known_bits_inner(rhs, query, depth + 1, stack)?,
                )
            } else {
                KnownBits::unknown(width)
            }
        }
        ConstantExprOpcode::Xor => {
            if let Some(rhs) = operand(1) {
                KnownBits::bitxor(
                    &lhs_bits,
                    &compute_known_bits_inner(rhs, query, depth + 1, stack)?,
                )
            } else {
                KnownBits::unknown(width)
            }
        }
        ConstantExprOpcode::Trunc => lhs_bits.trunc(width),
        ConstantExprOpcode::BitCast
        | ConstantExprOpcode::PtrToAddr
        | ConstantExprOpcode::PtrToInt
        | ConstantExprOpcode::IntToPtr => lhs_bits.zext_or_trunc(width),
        ConstantExprOpcode::AddrSpaceCast => KnownBits::unknown(width),
        ConstantExprOpcode::GetElementPtr => {
            let Some(source_ty) = expr.source_ty else {
                return Ok(KnownBits::unknown(width));
            };
            let indices = expr
                .operands
                .iter()
                .skip(1)
                .copied()
                .map(|id| value_from_slot(anchor, id));
            gep_known_bits_from_values(
                GepKnownBitsInput {
                    anchor,
                    width,
                    known: lhs_bits,
                    source_ty,
                    indices,
                },
                query,
                depth,
                stack,
            )?
        }
        // `if (auto *Splat = getSplatValue(I)) { computeKnownBits(Splat, Known,
        // Q, Depth + 1); break; }`, then `auto *Shuf =
        // dyn_cast<ShuffleVectorInst>(I); if (!Shuf) { Known.resetAll();
        // return; }`, which every expression takes.
        ConstantExprOpcode::ShuffleVector => {
            match Constant::try_from(anchor)
                .ok()
                .and_then(|constant| constant.splat_value(false))
            {
                Some(splat) => {
                    compute_known_bits_inner(splat.as_erased(), query, depth + 1, stack)?
                }
                None => KnownBits::unknown(width),
            }
        }
        ConstantExprOpcode::InsertElement | ConstantExprOpcode::ExtractElement => {
            KnownBits::unknown(width)
        }
    })
}

fn compute_instruction_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    inst: &InstructionData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    // Both callers -- `known_bits_from_operator` and `compute_known_bits_inner`
    // -- run `require_int_or_pointer_width` first, so `None` cannot arrive
    // here. Propagating rather than substituting `0` keeps that a fact of the
    // control flow instead of a claim in a comment: a third caller added
    // without the guard gets an error, not a zero-width `KnownBits` whose
    // predicates are all vacuously true.
    let width = require_int_or_pointer_width(value, query.data_layout())?;
    let known = match &inst.kind {
        InstructionKindData::Add(data) => {
            let BinaryOperands { lhs, rhs } =
                binary_operand_known_bits(value, data, query, depth, stack)?;
            Ok(KnownBits::add_with_flags(
                &lhs,
                &rhs,
                AddFlags::from_parts(
                    query.uses_instruction_info() && data.no_unsigned_wrap,
                    query.uses_instruction_info() && data.no_signed_wrap,
                ),
            ))
        }
        InstructionKindData::Sub(data) => {
            let BinaryOperands { lhs, rhs } =
                binary_operand_known_bits(value, data, query, depth, stack)?;
            Ok(KnownBits::sub_with_flags(
                &lhs,
                &rhs,
                SubFlags::from_parts(
                    query.uses_instruction_info() && data.no_unsigned_wrap,
                    query.uses_instruction_info() && data.no_signed_wrap,
                ),
            ))
        }
        InstructionKindData::Mul(data) => mul_known(value, data, query, depth, stack),
        InstructionKindData::Udiv(data) => {
            let BinaryOperands { lhs, rhs } =
                binary_operand_known_bits(value, data, query, depth, stack)?;
            Ok(KnownBits::udiv_with_exact(
                &lhs,
                &rhs,
                UdivFlags::from_parts(query.uses_instruction_info() && data.is_exact),
            ))
        }
        InstructionKindData::Sdiv(data) => {
            let BinaryOperands { lhs, rhs } =
                binary_operand_known_bits(value, data, query, depth, stack)?;
            Ok(KnownBits::sdiv_with_exact(
                &lhs,
                &rhs,
                SdivFlags::from_parts(query.uses_instruction_info() && data.is_exact),
            ))
        }
        InstructionKindData::Urem(data) => {
            binary_known(value, data, query, depth, stack, KnownBits::urem)
        }
        InstructionKindData::Srem(data) => {
            binary_known(value, data, query, depth, stack, KnownBits::srem)
        }
        InstructionKindData::Shl(data) => {
            let BinaryOperands { lhs, rhs } =
                binary_operand_known_bits(value, data, query, depth, stack)?;
            Ok(KnownBits::shl_with_flags(
                &lhs,
                &rhs,
                ShlFlags::from_parts(
                    query.uses_instruction_info() && data.no_unsigned_wrap,
                    query.uses_instruction_info() && data.no_signed_wrap,
                ),
                ShiftAmountKnowledge::MaybeZero,
            ))
        }
        InstructionKindData::Lshr(data) => {
            let BinaryOperands { lhs, rhs } =
                binary_operand_known_bits(value, data, query, depth, stack)?;
            Ok(KnownBits::lshr_with_flags(
                &lhs,
                &rhs,
                LshrFlags::from_parts(query.uses_instruction_info() && data.is_exact),
                ShiftAmountKnowledge::MaybeZero,
            ))
        }
        InstructionKindData::Ashr(data) => {
            let BinaryOperands { lhs, rhs } =
                binary_operand_known_bits(value, data, query, depth, stack)?;
            Ok(KnownBits::ashr_with_flags(
                &lhs,
                &rhs,
                AshrFlags::from_parts(query.uses_instruction_info() && data.is_exact),
                ShiftAmountKnowledge::MaybeZero,
            ))
        }
        InstructionKindData::And(data) => {
            bitwise_known(value, data, BinaryOpcode::And, query, depth, stack)
        }
        InstructionKindData::Or(data) => {
            bitwise_known(value, data, BinaryOpcode::Or, query, depth, stack)
        }
        InstructionKindData::Xor(data) => {
            bitwise_known(value, data, BinaryOpcode::Xor, query, depth, stack)
        }
        InstructionKindData::Cast(data) => cast_known(value, data, query, depth, stack),
        InstructionKindData::Select(data) => {
            let cond = value_from_slot(value, data.cond.get());
            let true_val = value_from_slot(value, data.true_val.get());
            let false_val = value_from_slot(value, data.false_val.get());
            let cond_bits = compute_known_bits_inner(cond, query, depth + 1, stack)?;
            if cond_bits.constant().is_some_and(|c| c.is_one()) {
                compute_known_bits_inner(true_val, query, depth + 1, stack)
            } else if cond_bits.constant().is_some_and(|c| c.is_zero()) {
                compute_known_bits_inner(false_val, query, depth + 1, stack)
            } else {
                let true_bits = compute_known_bits_inner(true_val, query, depth + 1, stack)?;
                let false_bits = compute_known_bits_inner(false_val, query, depth + 1, stack)?;
                Ok(true_bits.intersect_with(&false_bits))
            }
        }
        InstructionKindData::Phi(data) => phi_known_bits(value, data, query, depth, stack),
        InstructionKindData::Freeze(data) => {
            let src = value_from_slot(value, data.src.get());
            if is_guaranteed_not_to_be_undef_or_poison(
                src,
                query,
                depth + 1,
                UndefPoisonKind::PoisonOnly,
            )? {
                compute_known_bits_inner(src, query, depth + 1, stack)
            } else {
                Ok(KnownBits::unknown(width))
            }
        }
        InstructionKindData::Icmp(data) => icmp_known(value, data, query, depth, stack),
        InstructionKindData::Alloca(data) => Ok(alloca_known_bits(value, data, query)),
        InstructionKindData::Call(data) => call_known_bits(
            value,
            CallKnownBitsInputs {
                call: CallBaseParts::of_call(value.module.context(), data),
                instruction: inst,
            },
            query,
            depth,
            stack,
        ),
        InstructionKindData::Invoke(data) => call_known_bits(
            value,
            CallKnownBitsInputs {
                call: CallBaseParts::of_invoke(value.module.context(), data),
                instruction: inst,
            },
            query,
            depth,
            stack,
        ),
        InstructionKindData::Fadd(_)
        | InstructionKindData::Fsub(_)
        | InstructionKindData::Fmul(_)
        | InstructionKindData::Fdiv(_)
        | InstructionKindData::Frem(_)
        | InstructionKindData::Fcmp(_)
        | InstructionKindData::Load(_)
        | InstructionKindData::Store(_) => Ok(KnownBits::unknown(width)),
        InstructionKindData::Gep(data) => gep_known_bits(value, data, query, depth, stack),
        InstructionKindData::ExtractElement(data) => {
            extract_element_known_bits(value, data, query, depth, stack)
        }
        InstructionKindData::InsertElement(data) => {
            insert_element_known_bits(value, data, query, depth, stack)
        }
        InstructionKindData::ShuffleVector(data) => {
            shuffle_vector_known_bits(value, data, query, depth, stack)
        }
        InstructionKindData::Fneg(_)
        | InstructionKindData::VaArg(_)
        | InstructionKindData::ExtractValue(_)
        | InstructionKindData::InsertValue(_)
        | InstructionKindData::Fence(_)
        | InstructionKindData::AtomicCmpXchg(_)
        | InstructionKindData::AtomicRmw(_)
        | InstructionKindData::Switch(_)
        | InstructionKindData::IndirectBr(_)
        | InstructionKindData::CallBr(_)
        | InstructionKindData::LandingPad(_)
        | InstructionKindData::Resume(_)
        | InstructionKindData::CleanupPad(_)
        | InstructionKindData::CatchPad(_)
        | InstructionKindData::CatchReturn(_)
        | InstructionKindData::CleanupReturn(_)
        | InstructionKindData::CatchSwitch(_)
        | InstructionKindData::Ret(_)
        | InstructionKindData::Br(_)
        | InstructionKindData::Unreachable(_) => Ok(KnownBits::unknown(width)),
    }?;
    // `case Instruction::Load: if (MDNode *MD = Q.IIQ.getMetadata(…,
    //  LLVMContext::MD_range)) computeKnownBitsFromRangeMetadata(*MD, Known);`
    //
    // `Load` only. The `Call`/`Invoke` arm reads the same metadata, but *inside*
    // `call_known_bits` and before the `returned`-argument union, because the
    // conflict reset that follows that union exists to catch a disagreement
    // between the two. Hoisting the read to here would put it after the reset,
    // where the conflict survives.
    Ok(
        if query.uses_instruction_info() && matches!(&inst.kind, InstructionKindData::Load(_)) {
            known.union_with(&range_metadata_known_bits(value, inst, width))
        } else {
            known
        },
    )
}

fn range_metadata_known_bits<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    inst: &InstructionData,
    bit_width: u32,
) -> KnownBits {
    let Some(range_id) = inst.metadata().get(&MetadataAttachmentKind::Range) else {
        return KnownBits::unknown(bit_width);
    };
    let module_view = value.module();
    let module = module_view.core_ref();
    let store = module_view.metadata_store();
    let expected_ty = scalar_type_slot(module, value.ty().slot_trusting_same_module());
    let Some(ranges) = constant_ranges_from_metadata(
        module,
        &store,
        range_id.slot_trusting_same_module(),
        expected_ty,
    ) else {
        return KnownBits::unknown(bit_width);
    };
    ranges_known_bits(ranges, bit_width)
}

fn ranges_known_bits<I>(ranges: I, bit_width: u32) -> KnownBits
where
    I: IntoIterator<Item = ConstantRange>,
{
    let mut seen = false;
    let mut known = KnownBits::unknown(bit_width);
    known.set_all_conflict();
    for range in ranges {
        seen = true;
        let unsigned_max = range.unsigned_max().zext_or_trunc(bit_width);
        let unsigned_min = range.unsigned_min().zext_or_trunc(bit_width);
        let common_prefix_bits = unsigned_max.bitxor(&unsigned_min).count_leading_zeros();
        let mask = ApInt::bits_set(
            bit_width,
            bit_width.saturating_sub(common_prefix_bits),
            bit_width,
        );
        let range_known = KnownBits::from_zero_one(
            unsigned_max.clone().not().bitand(&mask),
            unsigned_max.bitand(&mask),
        )
        .unwrap_or_else(|_| KnownBits::unknown(bit_width));
        known = known.intersect_with(&range_known);
    }
    if !seen || known.has_conflict() {
        KnownBits::unknown(bit_width)
    } else {
        known
    }
}

struct CallKnownBitsInputs<'a> {
    call: CallBaseParts<'a>,
    instruction: &'a InstructionData,
}

/// `computeKnownBitsFromOperator`'s `case Instruction::Call: case
/// Instruction::Invoke:` arm.
///
/// The order of the four steps is load-bearing, not incidental. `!range`
/// metadata is read **first**, so that the conflict check after the
/// `returned`-argument union sees it; a call may carry range metadata saying one
/// thing and a `returned` argument saying another, and upstream's comment on
/// that reset ("If the function doesn't return properly for all input values
/// … there might be conflicts between the argument value and the range
/// metadata") names exactly that pair. `KnownBits::unionWith` ORs the known-bit
/// masks, so it is the operation that *creates* the conflict this discards.
fn call_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    inputs: CallKnownBitsInputs<'_>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let width = value_bit_width(anchor, query.data_layout()).unwrap_or(0);
    // `if (MDNode *MD = Q.IIQ.getMetadata(cast<Instruction>(I),
    //      LLVMContext::MD_range))
    //    computeKnownBitsFromRangeMetadata(*MD, Known);` — `Q.IIQ.getMetadata`
    // answers null when the query does not use instruction info.
    let mut known = if query.uses_instruction_info() {
        range_metadata_known_bits(anchor, inputs.instruction, width)
    } else {
        KnownBits::unknown(width)
    };
    // `if (std::optional<ConstantRange> Range = CB->getRange())
    //    Known = Known.unionWith(Range->toKnownBits());` — `getRange` reads the
    // called function's `range` as well as the call site's. `unionWith`
    // asserts equal widths, and the verifier rejects a `range` of another
    // width; llvmkit takes no runtime panic, so such a range adds nothing.
    if let Some(range) = inputs.call.range(anchor.module)
        && range.bit_width() == width
    {
        known = known.union_with(&range.to_known_bits());
    }
    // `if (const Value *RV = CB->getReturnedArgOperand())
    //    if (RV->getType() == I->getType()) { … }`
    if let Some(returned_arg) = returned_arg_operand(anchor)
        && returned_arg.ty() == anchor.ty()
    {
        known = known.union_with(&compute_known_bits_inner(
            returned_arg,
            query,
            depth + 1,
            stack,
        )?);
        // `if (Known.hasConflict()) Known.resetAll();`
        if known.has_conflict() {
            known = KnownBits::unknown(width);
        }
    }
    // `if (const IntrinsicInst *II = dyn_cast<IntrinsicInst>(I)) switch (…)`
    if let Some(semantic) = intrinsic_semantic_for_callee(anchor, inputs.call.callee) {
        let intrinsic_known =
            intrinsic_known_bits(anchor, semantic, inputs.call.args, query, depth, stack)?;
        known = known.union_with(&intrinsic_known);
    }
    Ok(known)
}

/// The argument a call marks `returned`, or `None`.
///
/// Ports `CallBase::getReturnedArgOperand`, which is
/// `getArgOperandWithAttribute(Attribute::Returned)` (`Instructions.cpp`). Both
/// of that routine's legs are load-bearing and each is the *only* one that sees
/// its own shape:
///
/// - `Attrs.hasAttrSomewhere(Kind, &Index)` — the call site's own parameter
///   attributes, which is where `call ptr @f(ptr %x, ptr returned %y)` files it
///   and the callee's declaration does not.
/// - `F->getAttributes().hasAttrSomewhere(Kind, &Index)` when the call names a
///   function directly — `declare ptr @f(ptr returned)` puts the attribute on
///   the declaration and a call site that does not repeat it still returns its
///   argument.
///
/// The two storages are keyed differently, which is the trap this routine
/// exists to hold in one place. A **call site** gives every argument its own
/// [`AttributeStorage`] and files it at `AttrIndex::Param(0)`
/// (`LLParser::parseOptionalParamAttrs` builds one storage per argument and
/// `AsmWriter` reads it back at `Param(0)`), so the parameter position is the
/// slice index, not the key. A **`Function`**'s single `AttributeList` keys
/// parameter `i` at `AttrIndex::Param(i)`. Reading either storage with the
/// other's key silently answers `None`.
pub(crate) fn returned_arg_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    call: Value<'ctx, B, C>,
) -> Option<Value<'ctx, B, C>> {
    // `dyn_cast<CallBase>`.
    let (args, callee, attrs) = match instruction_kind(call)? {
        InstructionKindData::Call(data) => (&data.args, data.callee.get(), data.attrs.get()),
        InstructionKindData::Invoke(data) => (&data.args, data.callee.get(), data.attrs.get()),
        InstructionKindData::CallBr(data) => (&data.args, data.callee.get(), data.attrs.get()),
        _ => return None,
    };
    let arg_attrs = call.module.call_attributes(attrs).arg_attrs();

    // `if (Attrs.hasAttrSomewhere(Kind, &Index))`.
    let index = returned_parameter_index(arg_attrs.len(), |index| {
        arg_attrs
            .get(index)
            .and_then(|attrs| attrs.get(AttrIndex::Param(0)))
            .is_some_and(has_returned)
    })
    // `if (const Function *F = getCalledFunction())
    //    if (F->getAttributes().hasAttrSomewhere(Kind, &Index))`.
    .or_else(|| {
        let callee = value_from_slot(call, callee);
        let ValueKindData::Function(data) = &callee.data().kind else {
            return None;
        };
        let attributes = data.attributes();
        returned_parameter_index(args.len(), |index| {
            u32::try_from(index).ok().is_some_and(|slot| {
                attributes
                    .get(AttrIndex::Param(slot))
                    .is_some_and(has_returned)
            })
        })
    })?;

    // `return getArgOperand(Index - AttributeList::FirstArgIndex);`
    Some(value_from_slot(call, args.get(index)?.get()))
}

/// The first parameter position below `count` for which `carries` holds.
///
/// Stands in for `AttributeList::hasAttrSomewhere`'s `Index` out-parameter,
/// already rebased to a parameter number.
fn returned_parameter_index<F: Fn(usize) -> bool>(count: usize, carries: F) -> Option<usize> {
    (0..count).find(|index| carries(*index))
}

fn has_returned(attrs: &[AttributeStored]) -> bool {
    attrs
        .iter()
        .any(|attr| matches!(attr, AttributeStored::Enum(AttrKind::Returned)))
}

fn intrinsic_semantic_for_callee<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    callee_id: ValueSlot,
) -> Option<IntrinsicSemantic> {
    semantic_for_callee(value_from_slot(anchor, callee_id))
}

fn intrinsic_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    semantic: IntrinsicSemantic,
    args: &[PublicationCell<ValueSlot>],
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let width = value_bit_width(anchor, query.data_layout()).unwrap_or(0);
    let arg = |idx: usize| {
        args.get(idx)
            .map(|cell| value_from_slot(anchor, cell.get()))
    };
    let arg_bits = |idx: usize, stack: &mut HashSet<ValueSlot>| -> IrResult<KnownBits> {
        let Some(value) = arg(idx) else {
            return Ok(KnownBits::unknown(width));
        };
        compute_known_bits_inner(value, query, depth + 1, stack)
    };
    match semantic {
        IntrinsicSemantic::Abs => {
            let input = arg_bits(0, stack)?;
            Ok(input.abs_with_int_min_poison(argument_is_const_one(arg(1))))
        }
        IntrinsicSemantic::BitReverse => Ok(arg_bits(0, stack)?.reverse_bits()),
        IntrinsicSemantic::Bswap => Ok(arg_bits(0, stack)?.byte_swap()),
        IntrinsicSemantic::Ctlz => {
            let input = arg_bits(0, stack)?;
            let mut possible = input.count_max_leading_zeros();
            if argument_is_const_one(arg(1)) {
                possible = possible.min(width.saturating_sub(1));
            }
            let mut known = KnownBits::unknown(width);
            known.set_known_zero_bits_from(bit_width_u32(possible));
            Ok(known)
        }
        IntrinsicSemantic::Cttz => {
            let input = arg_bits(0, stack)?;
            let mut possible = input.count_max_trailing_zeros();
            if argument_is_const_one(arg(1)) {
                possible = possible.min(width.saturating_sub(1));
            }
            let mut known = KnownBits::unknown(width);
            known.set_known_zero_bits_from(bit_width_u32(possible));
            Ok(known)
        }
        IntrinsicSemantic::Ctpop => {
            let input = arg_bits(0, stack)?;
            let mut known = KnownBits::unknown(width);
            known.set_known_zero_bits_from(bit_width_u32(input.count_max_population()));
            Ok(known)
        }
        IntrinsicSemantic::Fshl | IntrinsicSemantic::Fshr => {
            let Some(shift) = argument_constant(arg(2)) else {
                return Ok(KnownBits::unknown(width));
            };
            if width == 0 {
                return Ok(KnownBits::unknown(width));
            }
            let raw_shift = shift.try_zext_u64().unwrap_or(0);
            let shift = u32::try_from(raw_shift % u64::from(width)).unwrap_or(0);
            let left_shift = if semantic == IntrinsicSemantic::Fshr {
                width - shift
            } else {
                shift
            };
            let right_shift = width - left_shift;
            let lhs = arg_bits(0, stack)?;
            let rhs = arg_bits(1, stack)?;
            let left_shift_bits =
                KnownBits::make_constant(ApInt::from_words(width, &[u64::from(left_shift)]));
            let right_shift_bits =
                KnownBits::make_constant(ApInt::from_words(width, &[u64::from(right_shift)]));
            Ok(KnownBits::bitor(
                &KnownBits::shl(&lhs, &left_shift_bits),
                &KnownBits::lshr(&rhs, &right_shift_bits),
            ))
        }
        IntrinsicSemantic::UaddSat => {
            let lhs = arg_bits(0, stack)?;
            let rhs = arg_bits(1, stack)?;
            Ok(KnownBits::uadd_sat(&lhs, &rhs))
        }
        IntrinsicSemantic::UsubSat => {
            let lhs = arg_bits(0, stack)?;
            let rhs = arg_bits(1, stack)?;
            Ok(KnownBits::usub_sat(&lhs, &rhs))
        }
        IntrinsicSemantic::SaddSat => {
            let lhs = arg_bits(0, stack)?;
            let rhs = arg_bits(1, stack)?;
            Ok(KnownBits::sadd_sat(&lhs, &rhs))
        }
        IntrinsicSemantic::SsubSat => {
            let lhs = arg_bits(0, stack)?;
            let rhs = arg_bits(1, stack)?;
            Ok(KnownBits::ssub_sat(&lhs, &rhs))
        }
        IntrinsicSemantic::Umin => {
            let lhs = arg_bits(0, stack)?;
            let rhs = arg_bits(1, stack)?;
            Ok(KnownBits::umin(&lhs, &rhs))
        }
        IntrinsicSemantic::Umax => {
            let lhs = arg_bits(0, stack)?;
            let rhs = arg_bits(1, stack)?;
            Ok(KnownBits::umax(&lhs, &rhs))
        }
        IntrinsicSemantic::Smin => {
            let lhs = arg_bits(0, stack)?;
            let rhs = arg_bits(1, stack)?;
            Ok(KnownBits::smin(&lhs, &rhs))
        }
        IntrinsicSemantic::Smax => {
            let lhs = arg_bits(0, stack)?;
            let rhs = arg_bits(1, stack)?;
            Ok(KnownBits::smax(&lhs, &rhs))
        }
        IntrinsicSemantic::VectorReduceAdd => {
            let Some(vector) = arg(0) else {
                return Ok(KnownBits::unknown(width));
            };
            let TypeKind::FixedVector = vector.ty().kind() else {
                return Ok(KnownBits::unknown(width));
            };
            let Some((_, lanes, _)) = vector.ty().data().as_vector() else {
                return Ok(KnownBits::unknown(width));
            };
            Ok(compute_known_bits_inner(vector, query, depth + 1, stack)?.reduce_add(lanes.get()))
        }
        IntrinsicSemantic::PtrMask => {
            let ptr = arg_bits(0, stack)?;
            let mask = arg_bits(1, stack)?.anyext_or_trunc(width);
            Ok(KnownBits::bitand(&ptr, &mask))
        }
        IntrinsicSemantic::Vscale => {
            // `if (!II->getParent() || !II->getFunction()) break;` then
            // `Known = getVScaleRange(II->getFunction(), BitWidth).toKnownBits();`
            let Some(function) = enclosing_function(anchor) else {
                return Ok(KnownBits::unknown(width));
            };
            Ok(vscale_range(function, width)?.to_known_bits())
        }
        _ => Ok(KnownBits::unknown(width)),
    }
}

/// The range `vscale` can take inside `function`, read off its
/// `vscale_range` function attribute.
///
/// Ports `llvm::getVScaleRange` (`ValueTracking.cpp`). Upstream's
/// `Attribute::getVScaleRangeMin` / `getVScaleRangeMax` pair is
/// `AttributeStorage::vscale_range` here, and upstream's
/// `std::optional<unsigned>` max — where a packed `0` means "unbounded" — is
/// already an `Option<u32>` in [`crate::Attribute::VScaleRange`].
///
/// Fallible where upstream is not, for the reason
/// [`ConstantRange::new`](crate::ConstantRange::new) is: upstream asserts its
/// `Lower != Upper || isFullSet || isEmptySet` invariant in the
/// `ConstantRange` constructor and llvmkit returns the error instead. The one
/// input that can trip it is a `vscale_range(min, max)` with `max + 1 == min`,
/// which the verifier rejects.
pub fn vscale_range<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability>(
    function: FunctionValue<'ctx, R, B, C>,
    bit_width: u32,
) -> IrResult<ConstantRange> {
    let Some((attr_min, attr_max)) = function_vscale_range(function.as_erased()) else {
        // Without vscale_range, we only know that vscale is non-zero.
        return ConstantRange::new(ApInt::from_words(bit_width, &[1]), ApInt::zero(bit_width));
    };

    // Minimum is larger than vscale width, result is always poison.
    if bit_width_u32(attr_min) > bit_width {
        return Ok(ConstantRange::empty(bit_width));
    }

    let min = ApInt::from_words(bit_width, &[u64::from(attr_min)]);
    match attr_max {
        // `APInt(BitWidth, *AttrMax) + 1`: `attr_max` is known to fit in
        // `bit_width` by the test above, so adding one before the truncation
        // `from_words` performs is the same modular result.
        Some(attr_max) if bit_width_u32(attr_max) <= bit_width => ConstantRange::new(
            min,
            ApInt::from_words(bit_width, &[u64::from(attr_max) + 1]),
        ),
        _ => ConstantRange::new(min, ApInt::zero(bit_width)),
    }
}

/// The `vscale_range` pair on `function`, if that value really is a function
/// and carries the attribute. Ports `F->getFnAttribute(Attribute::VScaleRange)`.
fn function_vscale_range<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    function: Value<'ctx, B, C>,
) -> Option<(u32, Option<u32>)> {
    let ValueKindData::Function(data) = &function.data().kind else {
        return None;
    };
    data.attributes().vscale_range(AttrIndex::Function)
}

/// `match(V, m_VScale())`: a call to `@llvm.vscale`.
fn is_vscale_call<'ctx, B: ModuleBrand + 'ctx, C: Capability>(value: Value<'ctx, B, C>) -> bool {
    let callee = match instruction_kind(value) {
        Some(InstructionKindData::Call(data)) => data.callee.get(),
        Some(InstructionKindData::Invoke(data)) => data.callee.get(),
        _ => return false,
    };
    intrinsic_semantic_for_callee(value, callee) == Some(IntrinsicSemantic::Vscale)
}

/// The function an instruction belongs to, as a handle. `II->getFunction()` /
/// `Q.CxtI->getFunction()`; the walk itself is
/// [`enclosing_function_slot`], which already ports
/// `Instruction::getFunction`.
fn enclosing_function<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    instruction: Value<'ctx, B, C>,
) -> Option<FunctionValue<'ctx, crate::marker::Dyn, B, C>> {
    let slot = enclosing_function_slot(instruction)?;
    FunctionValue::try_from(value_from_slot(instruction, slot)).ok()
}

fn argument_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Option<Value<'ctx, B, C>>,
) -> Option<ApInt> {
    let value = value?;
    let width = value_bit_width(value, &value.module().data_layout()).unwrap_or(0);
    match &value.data().kind {
        ValueKindData::Constant(ConstantData::Int(words)) => Some(ApInt::from_words(width, words)),
        _ => None,
    }
}

fn argument_is_const_one<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Option<Value<'ctx, B, C>>,
) -> bool {
    argument_constant(value).is_some_and(|constant| constant.is_one())
}

fn bit_width_u32(value: u32) -> u32 {
    if value == 0 {
        0
    } else {
        u32::BITS - value.leading_zeros()
    }
}

/// The known bits of an `and` / `or` / `xor` given both operands' known bits.
///
/// Ports `llvm::analyzeKnownBitsFromAndXorOr`, which upstream exposes so
/// `SimplifyDemandedUseBits` can reuse the reasoning with operand bits it has
/// already narrowed rather than recomputing them.
///
/// `None` when `operation` is not one of the three — upstream reaches an
/// `llvm_unreachable` there, which is a caller precondition rather than a
/// reachable state.
///
/// Upstream's wrapper pins demanded elements to all lanes rather than
/// inheriting the caller's, and that is reproduced: only the odd-operand
/// refinement reads them, and it recurses on an operand of the whole
/// operation, not on a lane of it.
pub fn analyze_known_bits_from_and_xor_or<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    operation: Value<'ctx, B, C>,
    known_lhs: &KnownBits,
    known_rhs: &KnownBits,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<Option<KnownBits>> {
    let (data, opcode) = match instruction_kind(operation) {
        Some(InstructionKindData::And(data)) => (data, BinaryOpcode::And),
        Some(InstructionKindData::Or(data)) => (data, BinaryOpcode::Or),
        Some(InstructionKindData::Xor(data)) => (data, BinaryOpcode::Xor),
        _ => return Ok(None),
    };

    let lanes = match operation.ty().data().element_count() {
        Some(ElementCount {
            min,
            scalable: false,
        }) => min.get(),
        _ => 1,
    };
    let demanded = ApInt::all_ones(lanes);
    let query = query.with_temporary_demanded_elements(&demanded);

    let mut stack = HashSet::new();
    and_xor_or_known(
        operation,
        data,
        opcode,
        OperandKnownBits {
            lhs: known_lhs,
            rhs: known_rhs,
        },
        &query,
        depth,
        &mut stack,
    )
    .map(Some)
}

/// Known bits of a binary operator's two operands.
///
/// A named pair rather than `(KnownBits, KnownBits)`: both halves are the same
/// type, and it is returned to nine call sites that each destructure it, so a
/// transposition would compile and silently produce a wrong analysis result
/// rather than a type error.
struct BinaryOperands {
    lhs: KnownBits,
    rhs: KnownBits,
}

fn binary_operand_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &BinaryOpData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<BinaryOperands> {
    let lhs = compute_known_bits_inner(
        value_from_slot(anchor, data.lhs.get()),
        query,
        depth + 1,
        stack,
    )?;
    let rhs = compute_known_bits_inner(
        value_from_slot(anchor, data.rhs.get()),
        query,
        depth + 1,
        stack,
    )?;
    Ok(BinaryOperands { lhs, rhs })
}

fn binary_known<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &BinaryOpData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
    f: fn(&KnownBits, &KnownBits) -> KnownBits,
) -> IrResult<KnownBits> {
    let BinaryOperands { lhs, rhs } = binary_operand_known_bits(anchor, data, query, depth, stack)?;
    Ok(f(&lhs, &rhs))
}

fn mul_known<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &BinaryOpData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let lhs_value = value_from_slot(anchor, data.lhs.get());
    let rhs_value = value_from_slot(anchor, data.rhs.get());
    let lhs = compute_known_bits_inner(lhs_value, query, depth + 1, stack)?;
    let rhs = compute_known_bits_inner(rhs_value, query, depth + 1, stack)?;
    let mut known = KnownBits::mul(&lhs, &rhs);
    if query.uses_instruction_info() && data.no_signed_wrap {
        let mut is_known_non_negative = data.lhs.get() == data.rhs.get();
        let mut is_known_negative = false;
        if !is_known_non_negative {
            is_known_non_negative = (lhs.is_negative() && rhs.is_negative())
                || (lhs.is_non_negative() && rhs.is_non_negative());
            if !is_known_non_negative && data.no_unsigned_wrap {
                let one = KnownBits::make_constant(ApInt::from_words(lhs.bit_width(), &[1]));
                is_known_non_negative = KnownBits::sgt(&lhs, &one).unwrap_or(false)
                    || KnownBits::sgt(&rhs, &one).unwrap_or(false);
            }
            if !is_known_non_negative {
                is_known_negative =
                    (lhs.is_negative() && rhs.is_non_negative() && rhs.is_non_zero())
                        || (rhs.is_negative() && lhs.is_non_negative() && lhs.is_non_zero());
            }
        }
        if is_known_non_negative && !known.is_negative() {
            known.make_non_negative();
        } else if is_known_negative && !known.is_non_negative() {
            known.make_negative();
        }
    }
    Ok(known)
}

fn bitwise_known<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &BinaryOpData,
    opcode: BinaryOpcode,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let BinaryOperands { lhs, rhs } = binary_operand_known_bits(anchor, data, query, depth, stack)?;
    and_xor_or_known(
        anchor,
        data,
        opcode,
        OperandKnownBits {
            lhs: &lhs,
            rhs: &rhs,
        },
        query,
        depth,
        stack,
    )
}

/// The two operands' known bits, as `getKnownBitsFromAndXorOr` takes them.
struct OperandKnownBits<'k> {
    lhs: &'k KnownBits,
    rhs: &'k KnownBits,
}

/// Ports `getKnownBitsFromAndXorOr`: the `and` / `or` / `xor` answer given both
/// operands' known bits, plus the two idiom arms and the odd-operand
/// refinement that sharpen it.
fn and_xor_or_known<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &BinaryOpData,
    opcode: BinaryOpcode,
    operands: OperandKnownBits<'_>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let OperandKnownBits { lhs, rhs } = operands;
    // Both idiom arms below need a bit already known set somewhere, since what
    // they do is clear everything *above* the lowest one.
    let has_known_one = !lhs.one_mask().is_zero() || !rhs.one_mask().is_zero();

    let mut known = match opcode {
        BinaryOpcode::And => {
            let mut known = KnownBits::bitand(lhs, rhs);
            // `and(x, -x)` clears all but the lowest set bit. Upstream's
            // comment: `-(-x) == x`, so take whichever side gives the better
            // answer. Its `TODO` about InstCombine reassociating the `and` and
            // hiding the pattern is inherited.
            if has_known_one && is_negation_pair(anchor, data) {
                known = if lhs.count_max_trailing_zeros() <= rhs.count_max_trailing_zeros() {
                    lhs.blsi()
                } else {
                    rhs.blsi()
                };
            }
            known
        }
        BinaryOpcode::Or => KnownBits::bitor(lhs, rhs),
        BinaryOpcode::Xor => {
            let mut known = KnownBits::bitxor(lhs, rhs);
            // `xor(x, x - 1)` likewise. Upstream's `TODO` — that `xor(x, x - C)`
            // agrees with it on the demanded bits for any `C` — is inherited.
            if has_known_one && let Some(base) = xor_with_self_minus_one(anchor, data) {
                // The answer is about `x`, so pick the side that *is* `x`.
                known = if data.lhs.get() == base {
                    lhs.blsmsk()
                } else {
                    rhs.blsmsk()
                };
            }
            known
        }
        // Upstream's `llvm_unreachable("Invalid Op used in
        // 'analyzeKnownBitsFromAndXorOr'")`. Callers inside this module dispatch
        // on the opcode first; the public entry point rejects the others.
        _ => KnownBits::unknown(lhs.bit_width()),
    };

    // `and(x, add(x, -1))` always clears the low bit and `xor`/`or` always set
    // it; upstream generalises to `add(x, y)` for any odd `y`.
    if !known.is_known_zero(0)
        && !known.is_known_one(0)
        && let Some(odd) = bitwise_self_plus_odd_operand(anchor, data)
    {
        let odd_bits = compute_known_bits_inner(odd, query, depth + 1, stack)?;
        if odd_bits.count_min_trailing_ones() > 0 {
            if opcode == BinaryOpcode::And {
                known.set_known_zero_bit(0);
            } else {
                known.set_known_one_bit(0);
            }
        }
    }
    Ok(known)
}

/// Whether the two operands are `x` and `-x` in either order. Ports
/// `m_c_And(m_Value(X), m_Neg(m_Deferred(X)))`.
fn is_negation_pair<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &BinaryOpData,
) -> bool {
    let lhs = value_from_slot(anchor, data.lhs.get());
    let rhs = value_from_slot(anchor, data.rhs.get());
    is_negation_of_operand(rhs, lhs) || is_negation_of_operand(lhs, rhs)
}

/// The `x` of `xor(x, add(x, -1))`, matched in either order. Ports
/// `m_c_Xor(m_Value(X), m_Add(m_Deferred(X), m_AllOnes()))`.
fn xor_with_self_minus_one<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &BinaryOpData,
) -> Option<ValueSlot> {
    let lhs = data.lhs.get();
    let rhs = data.rhs.get();
    if is_add_of_all_ones(anchor, rhs, lhs) {
        return Some(lhs);
    }
    if is_add_of_all_ones(anchor, lhs, rhs) {
        return Some(rhs);
    }
    None
}

/// Whether `candidate` is `add base, -1`, with the `add` matched commutatively.
fn is_add_of_all_ones<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    candidate: ValueSlot,
    base: ValueSlot,
) -> bool {
    let candidate = value_from_slot(anchor, candidate);
    let Some(InstructionKindData::Add(data)) = instruction_kind(candidate) else {
        return false;
    };
    let (lhs, rhs) = (data.lhs.get(), data.rhs.get());
    (lhs == base && is_all_ones_constant(value_from_slot(candidate, rhs)))
        || (rhs == base && is_all_ones_constant(value_from_slot(candidate, lhs)))
}

fn bitwise_self_plus_odd_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &BinaryOpData,
) -> Option<Value<'ctx, B, C>> {
    let lhs_id = data.lhs.get();
    let rhs_id = data.rhs.get();
    self_plus_odd_operand(anchor, lhs_id, rhs_id)
        .or_else(|| self_plus_odd_operand(anchor, rhs_id, lhs_id))
}

fn self_plus_odd_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    base_id: ValueSlot,
    expr_id: ValueSlot,
) -> Option<Value<'ctx, B, C>> {
    let expr = value_from_slot(anchor, expr_id);
    let ValueKindData::Instruction(inst) = &expr.data().kind else {
        return None;
    };
    match &inst.kind {
        InstructionKindData::Add(data) => odd_operand_from_commutative(base_id, data, anchor),
        InstructionKindData::Sub(data) => {
            if data.lhs.get() == base_id {
                Some(value_from_slot(anchor, data.rhs.get()))
            } else if data.rhs.get() == base_id {
                Some(value_from_slot(anchor, data.lhs.get()))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn odd_operand_from_commutative<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    base_id: ValueSlot,
    data: &BinaryOpData,
    anchor: Value<'ctx, B, C>,
) -> Option<Value<'ctx, B, C>> {
    if data.lhs.get() == base_id {
        Some(value_from_slot(anchor, data.rhs.get()))
    } else if data.rhs.get() == base_id {
        Some(value_from_slot(anchor, data.lhs.get()))
    } else {
        None
    }
}

fn cast_known<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &CastOpData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let width = value_bit_width(anchor, query.data_layout()).unwrap_or(0);
    let src = value_from_slot(anchor, data.src.get());
    let src_bits = compute_known_bits_inner(src, query, depth + 1, stack)?;
    Ok(match data.kind {
        CastOpcode::Trunc => src_bits.trunc(width),
        CastOpcode::Zext => src_bits.zext(width),
        CastOpcode::Sext => src_bits.sext(width),
        CastOpcode::BitCast
        | CastOpcode::PtrToAddr
        | CastOpcode::PtrToInt
        | CastOpcode::IntToPtr => src_bits.zext_or_trunc(width),
        CastOpcode::AddrSpaceCast => KnownBits::unknown(width),
        CastOpcode::FpTrunc
        | CastOpcode::FpExt
        | CastOpcode::FpToUi
        | CastOpcode::FpToSi
        | CastOpcode::UiToFp
        | CastOpcode::SiToFp => KnownBits::unknown(width),
    })
}

fn icmp_known<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &CmpInstData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let lhs = compute_known_bits_inner(
        value_from_slot(anchor, data.lhs.get()),
        query,
        depth + 1,
        stack,
    )?;
    let rhs = compute_known_bits_inner(
        value_from_slot(anchor, data.rhs.get()),
        query,
        depth + 1,
        stack,
    )?;
    let result = match (lhs.constant(), rhs.constant()) {
        (Some(left), Some(right)) => Some(evaluate_icmp(data.predicate, &left, &right)),
        _ => known_icmp_from_bits(data.predicate, &lhs, &rhs),
    };
    Ok(match result {
        Some(true) => KnownBits::from_ap_int(ApInt::from_words(1, &[1])),
        Some(false) => KnownBits::from_ap_int(ApInt::zero(1)),
        None => KnownBits::unknown(1),
    })
}

fn known_icmp_from_bits(predicate: IntPredicate, lhs: &KnownBits, rhs: &KnownBits) -> Option<bool> {
    match predicate {
        IntPredicate::Eq => {
            if lhs.one_mask().intersects(rhs.zero_mask())
                || rhs.one_mask().intersects(lhs.zero_mask())
            {
                Some(false)
            } else {
                None
            }
        }
        IntPredicate::Ne => {
            known_icmp_from_bits(IntPredicate::Eq, lhs, rhs).map(core::ops::Not::not)
        }
        IntPredicate::Ugt => {
            if lhs.max_value().ule(&rhs.min_value()) {
                Some(false)
            } else if lhs.min_value().ugt(&rhs.max_value()) {
                Some(true)
            } else {
                None
            }
        }
        IntPredicate::Uge => {
            known_icmp_from_bits(IntPredicate::Ugt, rhs, lhs).map(core::ops::Not::not)
        }
        IntPredicate::Ult => known_icmp_from_bits(IntPredicate::Ugt, rhs, lhs),
        IntPredicate::Ule => known_icmp_from_bits(IntPredicate::Uge, rhs, lhs),
        IntPredicate::Sgt => {
            if lhs.signed_max_value().sle(&rhs.signed_min_value()) {
                Some(false)
            } else if lhs.signed_min_value().sgt(&rhs.signed_max_value()) {
                Some(true)
            } else {
                None
            }
        }
        IntPredicate::Sge => {
            known_icmp_from_bits(IntPredicate::Sgt, rhs, lhs).map(core::ops::Not::not)
        }
        IntPredicate::Slt => known_icmp_from_bits(IntPredicate::Sgt, rhs, lhs),
        IntPredicate::Sle => known_icmp_from_bits(IntPredicate::Sge, rhs, lhs),
    }
}

fn evaluate_icmp(predicate: IntPredicate, lhs: &ApInt, rhs: &ApInt) -> bool {
    match predicate {
        IntPredicate::Eq => lhs.eq_ap_int(rhs),
        IntPredicate::Ne => !lhs.eq_ap_int(rhs),
        IntPredicate::Ugt => lhs.ugt(rhs),
        IntPredicate::Uge => lhs.uge(rhs),
        IntPredicate::Ult => lhs.ult(rhs),
        IntPredicate::Ule => lhs.ule(rhs),
        IntPredicate::Sgt => lhs.sgt(rhs),
        IntPredicate::Sge => lhs.sge(rhs),
        IntPredicate::Slt => lhs.slt(rhs),
        IntPredicate::Sle => lhs.sle(rhs),
    }
}

/// The binary operator closing a simple two-predecessor recurrence, split into
/// the parts the known-bits arms need.
struct SimpleRecurrence {
    /// The recurrence's binary opcode.
    opcode: BinaryOpcode,
    /// The value entering the phi from outside the loop.
    start: ValueSlot,
    /// The other operand of the binary operator — the step.
    step: ValueSlot,
    /// Whether the phi is the binary operator's *left* operand. Upstream reads
    /// this back as `BO->getOperand(0) != I` to reject the arms where operand
    /// order matters (`shl`/`lshr`/`ashr`/`udiv` and `sub`).
    phi_is_left_operand: bool,
    /// `nsw` on the binary operator, already gated on `UseInstrInfo`.
    no_signed_wrap: bool,
    /// `nuw` on the binary operator, already gated on `UseInstrInfo`.
    no_unsigned_wrap: bool,
    /// `exact` on the binary operator, already gated on `UseInstrInfo`.
    is_exact: bool,
    /// The binary operator itself — upstream's `BinaryOperator *&BO` out-parameter.
    increment: ValueSlot,
}

/// The binary operator's opcode and operands, for any binary opcode.
///
/// Upstream reaches this through `dyn_cast<BinaryOperator>`, which is opcode-
/// blind; the opcode is only inspected afterwards. Matching the same set here
/// keeps the *first* qualifying operand the match, exactly as upstream does —
/// narrowing this to the opcodes the known-bits arms use would let a second
/// incoming value be matched where upstream stops at the first.
pub(crate) fn binary_operator_parts(
    kind: &InstructionKindData,
) -> Option<(BinaryOpcode, &BinaryOpData)> {
    Some(match kind {
        InstructionKindData::Add(b) => (BinaryOpcode::Add, b),
        InstructionKindData::Sub(b) => (BinaryOpcode::Sub, b),
        InstructionKindData::Mul(b) => (BinaryOpcode::Mul, b),
        InstructionKindData::Udiv(b) => (BinaryOpcode::Udiv, b),
        InstructionKindData::Sdiv(b) => (BinaryOpcode::Sdiv, b),
        InstructionKindData::Urem(b) => (BinaryOpcode::Urem, b),
        InstructionKindData::Srem(b) => (BinaryOpcode::Srem, b),
        InstructionKindData::Shl(b) => (BinaryOpcode::Shl, b),
        InstructionKindData::Lshr(b) => (BinaryOpcode::Lshr, b),
        InstructionKindData::Ashr(b) => (BinaryOpcode::Ashr, b),
        InstructionKindData::And(b) => (BinaryOpcode::And, b),
        InstructionKindData::Or(b) => (BinaryOpcode::Or, b),
        InstructionKindData::Xor(b) => (BinaryOpcode::Xor, b),
        InstructionKindData::Fadd(b) => (BinaryOpcode::Fadd, b),
        InstructionKindData::Fsub(b) => (BinaryOpcode::Fsub, b),
        InstructionKindData::Fmul(b) => (BinaryOpcode::Fmul, b),
        InstructionKindData::Fdiv(b) => (BinaryOpcode::Fdiv, b),
        InstructionKindData::Frem(b) => (BinaryOpcode::Frem, b),
        _ => return None,
    })
}

/// Match `%iv = phi [start, %entry], [%iv.next, %backedge]` where `%iv.next`
/// is a binary operator with `%iv` as one operand.
///
/// Ports `matchSimpleRecurrence` / `matchTwoInputRecurrence`
/// (`ValueTracking.cpp`).
fn match_simple_recurrence<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    phi: Value<'ctx, B, C>,
    data: &PhiData,
    uses_instruction_info: bool,
) -> Option<SimpleRecurrence> {
    let incoming = data.incoming.borrow();
    if incoming.len() != 2 {
        return None;
    }
    for index in 0..2 {
        let candidate = value_from_slot(phi, incoming[index].0.get());
        let ValueKindData::Instruction(inst) = &candidate.data().kind else {
            continue;
        };
        let Some((opcode, operands)) = binary_operator_parts(&inst.kind) else {
            continue;
        };
        let lhs = operands.lhs.get();
        let rhs = operands.rhs.get();
        let phi_slot = phi.slot_trusting_same_module();
        if lhs != phi_slot && rhs != phi_slot {
            continue;
        }
        let phi_is_left_operand = lhs == phi_slot;
        return Some(SimpleRecurrence {
            opcode,
            start: incoming[1 - index].0.get(),
            step: if phi_is_left_operand { rhs } else { lhs },
            phi_is_left_operand,
            no_signed_wrap: uses_instruction_info && operands.no_signed_wrap,
            no_unsigned_wrap: uses_instruction_info && operands.no_unsigned_wrap,
            is_exact: uses_instruction_info && operands.is_exact,
            increment: incoming[index].0.get(),
        });
    }
    None
}

/// Known bits for a `phi`.
///
/// Ports the `Instruction::PHI` arm of `computeKnownBitsFromOperator`
/// (`ValueTracking.cpp`): first the simple-recurrence facts, then — only if
/// those left the result unknown — the intersection over the incoming values.
///
/// Two pieces of upstream's arm are **not** ported, both because llvmkit does
/// not model what they read. Neither can make an answer wrong; each only
/// leaves it weaker:
///
/// - The per-edge context instruction (`RecQ.CxtI = P->getIncomingBlock(..)`)
///   that lets upstream evaluate an incoming value at the edge it flows in on.
/// - The `m_Br(m_c_ICmp(..))` refinement that narrows an incoming value by the
///   branch condition guarding its edge.
///
/// One piece is deliberately **not** copied, and it is narrower than the whole
/// guard. Upstream gates the intersection loop on
/// `Depth < MaxAnalysisRecursionDepth - 1` **and** then recurses at the fixed
/// depth `MaxAnalysisRecursionDepth - 1`, capping the search under an incoming
/// value at one level so it does not "spin around in loops". The *gate* is
/// ported below. The *fixed recursion depth* is not: llvmkit recurses at
/// `depth + 1`, because it already terminates by a different mechanism — the
/// `stack` set rejects re-entering a value that is mid-computation — and
/// because [`compute_known_bits_inner`] memoizes on `(slot, query)` with no
/// depth component. Entering an incoming value at a fixed deep depth would
/// cache the weak answer computed there and hand it to a later shallow query
/// of the same value. The result is that llvmkit can answer *more* precisely
/// than upstream for a shallow phi, never less; keying the known-bits cache by
/// depth is what makes the fixed depth portable.
fn phi_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &PhiData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let width = value_bit_width(value, query.data_layout()).unwrap_or(0);
    let mut known = KnownBits::unknown(width);

    if let Some(recurrence) = match_simple_recurrence(value, data, query.uses_instruction_info()) {
        known = recurrence_known_bits(value, &recurrence, query, depth, stack)?;
    }

    // Unreachable blocks may have zero-operand PHI nodes.
    let incoming = data.incoming.borrow();
    if incoming.is_empty() {
        return Ok(known);
    }

    // Otherwise take the intersection of the incoming known-bit sets, taking
    // conservative care to avoid excessive recursion. Upstream's guard is
    // `if (Depth < MaxAnalysisRecursionDepth - 1 && Known.isUnknown())`; both
    // halves are ported.
    if depth >= query.max_depth().saturating_sub(1) || !known.is_unknown() {
        return Ok(known);
    }
    // `None` until the first non-self incoming is folded in, which is what
    // upstream's `Known.setAllConflict()` seed achieves — conflict is the
    // identity of `intersectWith`. It also covers upstream's
    // `isa_and_nonnull<UndefValue>(P->hasConstantValue())` guard: a phi whose
    // every incoming is a self reference leaves `result` at `None` and answers
    // unknown, which is where that guard's `break` lands too.
    let mut result: Option<KnownBits> = None;
    for (incoming_value, _) in incoming.iter() {
        // Skip direct self references.
        if incoming_value.get() == value.slot_trusting_same_module() {
            continue;
        }
        let next = compute_known_bits_inner(
            value_from_slot(value, incoming_value.get()),
            query,
            depth + 1,
            stack,
        )?;
        result = Some(match result {
            Some(accumulated) => accumulated.intersect_with(&next),
            None => next,
        });
        // If all bits have been ruled out, there is no need to check more
        // operands.
        if result.as_ref().is_some_and(KnownBits::is_unknown) {
            break;
        }
    }
    Ok(result.unwrap_or(known))
}

/// The simple-recurrence half of the `PHI` arm.
fn recurrence_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    phi: Value<'ctx, B, C>,
    recurrence: &SimpleRecurrence,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let width = value_bit_width(phi, query.data_layout()).unwrap_or(0);
    let mut known = KnownBits::unknown(width);
    let start = value_from_slot(phi, recurrence.start);

    match recurrence.opcode {
        // A shift or udiv recurrence tells us what is shifted in, which
        // combines with the start value to bound the result. For `urem` the
        // result can never exceed the start value, and the phi may be either
        // operand — so unlike the others it does not require the phi on the
        // left.
        BinaryOpcode::Shl
        | BinaryOpcode::Lshr
        | BinaryOpcode::Ashr
        | BinaryOpcode::Udiv
        | BinaryOpcode::Urem => {
            if !recurrence.phi_is_left_operand && recurrence.opcode != BinaryOpcode::Urem {
                return Ok(known);
            }
            let start_bits = compute_known_bits_inner(start, query, depth + 1, stack)?;
            match recurrence.opcode {
                // A shl recurrence will only increase the trailing zeros.
                BinaryOpcode::Shl => {
                    known.mark_low_bits_zero(start_bits.count_min_trailing_zeros());
                }
                // lshr, udiv, and urem recurrences preserve the leading zeros
                // of the start value.
                BinaryOpcode::Lshr | BinaryOpcode::Udiv | BinaryOpcode::Urem => {
                    known.mark_high_bits_zero(start_bits.count_min_leading_zeros());
                }
                // An ashr recurrence extends the initial sign bit.
                BinaryOpcode::Ashr => {
                    known.mark_high_bits_zero(start_bits.count_min_leading_zeros());
                    known.mark_high_bits_one(start_bits.count_min_leading_ones());
                }
                other => unreachable!(
                    "the enclosing arm admits only shl/lshr/ashr/udiv/urem, got {other:?}"
                ),
            }
        }

        // Operations where low zero bits in both operands give low zero bits
        // in the result.
        BinaryOpcode::Add
        | BinaryOpcode::Sub
        | BinaryOpcode::And
        | BinaryOpcode::Or
        | BinaryOpcode::Mul => {
            let step = value_from_slot(phi, recurrence.step);
            let start_bits = compute_known_bits_inner(start, query, depth + 1, stack)?;
            let step_bits = compute_known_bits_inner(step, query, depth + 1, stack)?;
            known.mark_low_bits_zero(
                start_bits
                    .count_min_trailing_zeros()
                    .min(step_bits.count_min_trailing_zeros()),
            );

            if !recurrence.no_signed_wrap {
                return Ok(known);
            }
            // With nsw, the sign of the start value and the step bound the
            // sign of every iterate: the recurrence can only stay on that side
            // or be poison.
            match recurrence.opcode {
                // (add nsw non-negative, non-negative) --> non-negative
                // (add nsw negative, negative) --> negative
                BinaryOpcode::Add => {
                    if start_bits.is_non_negative() && step_bits.is_non_negative() {
                        known.make_non_negative();
                    } else if start_bits.is_negative() && step_bits.is_negative() {
                        known.make_negative();
                    }
                }
                // (sub nsw non-negative, negative) --> non-negative
                // (sub nsw negative, non-negative) --> negative
                BinaryOpcode::Sub => {
                    if !recurrence.phi_is_left_operand {
                        return Ok(known);
                    }
                    if start_bits.is_non_negative() && step_bits.is_negative() {
                        known.make_non_negative();
                    } else if start_bits.is_negative() && step_bits.is_non_negative() {
                        known.make_negative();
                    }
                }
                // (mul nsw non-negative, non-negative) --> non-negative
                BinaryOpcode::Mul => {
                    if start_bits.is_non_negative() && step_bits.is_non_negative() {
                        known.make_non_negative();
                    }
                }
                // `and` and `or` reach here only if they somehow carry `nsw`;
                // upstream's `dyn_cast<OverflowingBinaryOperator>` rejects them
                // before the switch, and this is where that rejection lands.
                BinaryOpcode::And | BinaryOpcode::Or => {}
                other => {
                    unreachable!("the enclosing arm admits only add/sub/and/or/mul, got {other:?}")
                }
            }
        }

        // Every other binary opcode: upstream's `default: break` — the
        // recurrence contributes nothing.
        BinaryOpcode::Sdiv
        | BinaryOpcode::Srem
        | BinaryOpcode::Xor
        | BinaryOpcode::Fadd
        | BinaryOpcode::Fsub
        | BinaryOpcode::Fmul
        | BinaryOpcode::Fdiv
        | BinaryOpcode::Frem => {}
    }
    Ok(known)
}

// --------------------------------------------------------------------------
// Sign-bit counting
// --------------------------------------------------------------------------

/// Number of times the sign bit is replicated into the high bits of `value`.
///
/// At least one bit always equals the sign bit (itself), so the answer is
/// never zero. Ports `llvm::ComputeNumSignBits` (`ValueTracking.cpp`).
pub fn compute_num_sign_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<u32> {
    let mut stack = HashSet::new();
    compute_num_sign_bits_inner(value, query, 0, &mut stack)
}

/// Bits needed to represent `value` as a signed number — its scalar width less
/// the replicated sign bits, plus one for the sign itself. Ports
/// `llvm::ComputeMaxSignificantBits`.
pub fn compute_max_significant_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<u32> {
    let width = value_bit_width(value, query.data_layout()).unwrap_or(0);
    let sign_bits = compute_num_sign_bits(value, query)?;
    Ok(width.saturating_sub(sign_bits).saturating_add(1))
}

/// Ports `ComputeNumSignBits` — the assert-wrapped caller of
/// `ComputeNumSignBitsImpl`, which upstream uses to hold the "at least one
/// sign bit" invariant. Here the floor is enforced rather than asserted, so a
/// zero can never escape into arithmetic that subtracts from it.
fn compute_num_sign_bits_inner<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<u32> {
    Ok(compute_num_sign_bits_impl(value, query, depth, stack)?.max(1))
}

/// Ports `ComputeNumSignBitsImpl` (`ValueTracking.cpp`).
///
/// The vector arms (`BitCast` across element widths, `ShuffleVector`,
/// `ExtractElement`'s demanded-element tracking) are not ported: they read
/// `getShuffleDemandedElts`, which llvmkit does not model. Each falls through
/// to the `computeKnownBits` tail, which is what upstream's own `break` in
/// those arms does when the pattern does not match — weaker, never wrong.
fn compute_num_sign_bits_impl<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<u32> {
    let ty_bits = value_bit_width(value, query.data_layout()).unwrap_or(0);
    if ty_bits == 0 {
        return Ok(1);
    }
    if depth >= query.max_depth() {
        return Ok(1);
    }
    if stack.contains(&value.slot_trusting_same_module()) {
        return Ok(1);
    }
    stack.insert(value.slot_trusting_same_module());
    let answer = compute_num_sign_bits_operator(value, query, depth, stack, ty_bits);
    stack.remove(&value.slot_trusting_same_module());
    let first_answer = answer?;

    // `FirstAnswer` is what the operator switch established before falling
    // through; the tail below can only improve on it.
    if let Some(exact) = first_answer.exact {
        return Ok(exact);
    }

    // Finally, if the top bits are provably all zeros or all ones, use that.
    let known = compute_known_bits(value, query)?;
    Ok(first_answer.floor.max(known.count_min_sign_bits()))
}

/// What the operator switch concluded: either an `exact` answer it returned
/// outright, or a `floor` it established before falling through to the
/// `computeKnownBits` tail. Upstream spells these as `return` versus assigning
/// `FirstAnswer` and `break`ing.
struct SignBitsFromOperator {
    exact: Option<u32>,
    floor: u32,
}

impl SignBitsFromOperator {
    fn exact(bits: u32) -> Self {
        Self {
            exact: Some(bits),
            floor: 1,
        }
    }
    fn fall_through() -> Self {
        Self {
            exact: None,
            floor: 1,
        }
    }
    fn floor(bits: u32) -> Self {
        Self {
            exact: None,
            floor: bits,
        }
    }
}

/// The operator switch of `ComputeNumSignBitsImpl`.
fn compute_num_sign_bits_operator<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
    ty_bits: u32,
) -> IrResult<SignBitsFromOperator> {
    let ValueKindData::Instruction(inst) = &value.data().kind else {
        return Ok(SignBitsFromOperator::fall_through());
    };
    let limit = u64::from(ty_bits);

    match &inst.kind {
        InstructionKindData::Cast(data) => {
            let src = value_from_slot(value, data.src.get());
            let src_bits = value_bit_width(src, query.data_layout()).unwrap_or(0);
            match data.kind {
                // sext adds exactly the widened bits to the source's count.
                CastOpcode::Sext => {
                    let tmp = compute_num_sign_bits_inner(src, query, depth + 1, stack)?;
                    Ok(SignBitsFromOperator::exact(
                        tmp.saturating_add(ty_bits.saturating_sub(src_bits)),
                    ))
                }
                // trunc keeps whatever sign bits survive the narrowing.
                CastOpcode::Trunc => {
                    let tmp = compute_num_sign_bits_inner(src, query, depth + 1, stack)?;
                    let lost = src_bits.saturating_sub(ty_bits);
                    Ok(SignBitsFromOperator::exact(if tmp > lost {
                        tmp - lost
                    } else {
                        1
                    }))
                }
                _ => Ok(SignBitsFromOperator::fall_through()),
            }
        }

        // sdiv X, C adds floor(log2 C) sign bits for a strictly positive C.
        InstructionKindData::Sdiv(data) => {
            let rhs = value_from_slot(value, data.rhs.get());
            let Some(denominator) = argument_constant(Some(rhs)) else {
                return Ok(SignBitsFromOperator::fall_through());
            };
            // Ignore a non-positive denominator.
            if !denominator.is_strictly_positive() {
                return Ok(SignBitsFromOperator::fall_through());
            }
            let lhs = value_from_slot(value, data.lhs.get());
            let num_bits = compute_num_sign_bits_inner(lhs, query, depth + 1, stack)?;
            let added = denominator.log_base2().unwrap_or(0);
            Ok(SignBitsFromOperator::exact(
                ty_bits.min(num_bits.saturating_add(added)),
            ))
        }

        // srem X, C lands in (-C, C) for a strictly positive C, which bounds
        // the leading sign bits below by `ty_bits - ceilLogBase2(C)`.
        InstructionKindData::Srem(data) => {
            let lhs = value_from_slot(value, data.lhs.get());
            let mut tmp = compute_num_sign_bits_inner(lhs, query, depth + 1, stack)?;
            let rhs = value_from_slot(value, data.rhs.get());
            if let Some(denominator) = argument_constant(Some(rhs))
                && denominator.is_strictly_positive()
            {
                tmp = tmp.max(ty_bits.saturating_sub(denominator.ceil_log_base2()));
            }
            Ok(SignBitsFromOperator::exact(tmp))
        }

        // ashr X, C adds C sign bits.
        InstructionKindData::Ashr(data) => {
            let lhs = value_from_slot(value, data.lhs.get());
            let tmp = compute_num_sign_bits_inner(lhs, query, depth + 1, stack)?;
            let rhs = value_from_slot(value, data.rhs.get());
            let Some(shift_amount) = argument_constant(Some(rhs)) else {
                return Ok(SignBitsFromOperator::exact(tmp));
            };
            let amount = shift_amount.limited_value(limit);
            if amount >= limit {
                // Bad shift.
                return Ok(SignBitsFromOperator::fall_through());
            }
            let amount = u32::try_from(amount).unwrap_or(ty_bits);
            Ok(SignBitsFromOperator::exact(
                tmp.saturating_add(amount).min(ty_bits),
            ))
        }

        // shl destroys sign bits.
        InstructionKindData::Shl(data) => {
            let rhs = value_from_slot(value, data.rhs.get());
            let Some(shift_amount) = argument_constant(Some(rhs)) else {
                return Ok(SignBitsFromOperator::fall_through());
            };
            let amount = shift_amount.limited_value(limit);
            if amount >= limit {
                // Bad shift.
                return Ok(SignBitsFromOperator::fall_through());
            }
            let amount = u32::try_from(amount).unwrap_or(ty_bits);
            // Upstream additionally looks through a `zext` whose extended bits
            // are all shifted out, treating it as a `sext`. That arm needs the
            // matcher DSL against the shift amount; without it this falls
            // through to the known-bits tail, which is weaker, never wrong.
            let lhs = value_from_slot(value, data.lhs.get());
            let tmp = compute_num_sign_bits_inner(lhs, query, depth + 1, stack)?;
            if amount >= tmp {
                // Shifted all sign bits out.
                return Ok(SignBitsFromOperator::fall_through());
            }
            Ok(SignBitsFromOperator::exact(tmp - amount))
        }

        // Logical binary ops preserve the sign bits at worst. Upstream records
        // this as `FirstAnswer` and breaks, so the known-bits tail can still
        // improve on it — hence `floor` rather than `exact`.
        InstructionKindData::And(data)
        | InstructionKindData::Or(data)
        | InstructionKindData::Xor(data) => {
            let lhs = value_from_slot(value, data.lhs.get());
            let tmp = compute_num_sign_bits_inner(lhs, query, depth + 1, stack)?;
            if tmp == 1 {
                return Ok(SignBitsFromOperator::fall_through());
            }
            let rhs = value_from_slot(value, data.rhs.get());
            let tmp2 = compute_num_sign_bits_inner(rhs, query, depth + 1, stack)?;
            Ok(SignBitsFromOperator::floor(tmp.min(tmp2)))
        }

        // The minimum over both arms. Upstream's signed min/max clamp
        // recognition (`isSignedMinMaxClamp`) needs the matcher DSL and is not
        // ported, so this is the plain two-arm minimum.
        InstructionKindData::Select(data) => {
            let true_val = value_from_slot(value, data.true_val.get());
            let tmp = compute_num_sign_bits_inner(true_val, query, depth + 1, stack)?;
            if tmp == 1 {
                return Ok(SignBitsFromOperator::fall_through());
            }
            let false_val = value_from_slot(value, data.false_val.get());
            let tmp2 = compute_num_sign_bits_inner(false_val, query, depth + 1, stack)?;
            Ok(SignBitsFromOperator::exact(tmp.min(tmp2)))
        }

        // add carries at most one bit, so at worst one more than its inputs.
        InstructionKindData::Add(data) => {
            let lhs = value_from_slot(value, data.lhs.get());
            let tmp = compute_num_sign_bits_inner(lhs, query, depth + 1, stack)?;
            if tmp == 1 {
                return Ok(SignBitsFromOperator::fall_through());
            }
            // Special case decrementing a value (add X, -1).
            let rhs = value_from_slot(value, data.rhs.get());
            if argument_constant(Some(rhs)).is_some_and(|c| c.is_all_ones()) {
                let known = compute_known_bits_inner(lhs, query, depth + 1, stack)?;
                // A 0-or-1 input gives 0/-1 out, which is all sign bits set.
                if known
                    .zero_mask()
                    .bitor(&ApInt::from_words(ty_bits, &[1]))
                    .is_all_ones()
                {
                    return Ok(SignBitsFromOperator::exact(ty_bits));
                }
                // Subtracting one from a positive number cannot carry out.
                if known.is_non_negative() {
                    return Ok(SignBitsFromOperator::exact(tmp));
                }
            }
            let tmp2 = compute_num_sign_bits_inner(rhs, query, depth + 1, stack)?;
            if tmp2 == 1 {
                return Ok(SignBitsFromOperator::fall_through());
            }
            Ok(SignBitsFromOperator::exact(tmp.min(tmp2).saturating_sub(1)))
        }

        InstructionKindData::Sub(data) => {
            let rhs = value_from_slot(value, data.rhs.get());
            let tmp2 = compute_num_sign_bits_inner(rhs, query, depth + 1, stack)?;
            if tmp2 == 1 {
                return Ok(SignBitsFromOperator::fall_through());
            }
            // Handle negation (sub 0, X).
            let lhs = value_from_slot(value, data.lhs.get());
            if argument_constant(Some(lhs)).is_some_and(|c| c.is_zero()) {
                let known = compute_known_bits_inner(rhs, query, depth + 1, stack)?;
                // A 0-or-1 input gives 0/-1 out, which is all sign bits set.
                if known
                    .zero_mask()
                    .bitor(&ApInt::from_words(ty_bits, &[1]))
                    .is_all_ones()
                {
                    return Ok(SignBitsFromOperator::exact(ty_bits));
                }
                // Negating a positive keeps the operand's sign-bit count.
                if known.is_non_negative() {
                    return Ok(SignBitsFromOperator::exact(tmp2));
                }
                // Otherwise fall into the generic sub reasoning below.
            }
            let tmp = compute_num_sign_bits_inner(lhs, query, depth + 1, stack)?;
            if tmp == 1 {
                return Ok(SignBitsFromOperator::fall_through());
            }
            Ok(SignBitsFromOperator::exact(tmp.min(tmp2).saturating_sub(1)))
        }

        // A mul's output has at most the sum of its inputs' valid bits.
        InstructionKindData::Mul(data) => {
            let lhs = value_from_slot(value, data.lhs.get());
            let lhs_bits = compute_num_sign_bits_inner(lhs, query, depth + 1, stack)?;
            if lhs_bits == 1 {
                return Ok(SignBitsFromOperator::fall_through());
            }
            let rhs = value_from_slot(value, data.rhs.get());
            let rhs_bits = compute_num_sign_bits_inner(rhs, query, depth + 1, stack)?;
            if rhs_bits == 1 {
                return Ok(SignBitsFromOperator::fall_through());
            }
            let valid = (ty_bits.saturating_sub(lhs_bits).saturating_add(1))
                .saturating_add(ty_bits.saturating_sub(rhs_bits).saturating_add(1));
            Ok(SignBitsFromOperator::exact(if valid > ty_bits {
                1
            } else {
                ty_bits - valid + 1
            }))
        }

        // The minimum over the incoming values. Upstream declines phis with
        // more than four incoming edges, and so does this.
        InstructionKindData::Phi(data) => {
            let incoming = data.incoming.borrow();
            // Unreachable blocks may have zero-operand PHI nodes.
            if incoming.is_empty() || incoming.len() > 4 {
                return Ok(SignBitsFromOperator::fall_through());
            }
            let mut tmp = ty_bits;
            for (incoming_value, _) in incoming.iter() {
                if tmp == 1 {
                    return Ok(SignBitsFromOperator::exact(1));
                }
                let operand = value_from_slot(value, incoming_value.get());
                tmp = tmp.min(compute_num_sign_bits_inner(
                    operand,
                    query,
                    depth + 1,
                    stack,
                )?);
            }
            Ok(SignBitsFromOperator::exact(tmp))
        }

        _ => Ok(SignBitsFromOperator::fall_through()),
    }
}

// --------------------------------------------------------------------------
// Value-level sign, power-of-two and equality predicates
// --------------------------------------------------------------------------

/// The instruction payload behind `value`, or `None` when it is not one.
///
/// Upstream reaches the same values through `dyn_cast<Operator>`, which also
/// admits constant expressions. llvmkit stores those in a separate arm of
/// `ValueKindData`, so a caller that wants both has to ask twice; every arm
/// ported below inspects instructions only, matching what upstream's switches
/// actually reach for the opcodes they name.
pub(crate) fn instruction_kind<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<&'ctx InstructionKindData> {
    match &value.data().kind {
        ValueKindData::Instruction(inst) => Some(&inst.kind),
        _ => None,
    }
}

/// Return true when the sign bit of `value` is known zero.
///
/// Ports `llvm::isKnownNonNegative` (`ValueTracking.cpp`).
pub fn is_known_non_negative<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    Ok(compute_known_bits(value, query)?.is_non_negative())
}

/// Return true when the sign bit of `value` is known one.
///
/// Ports `llvm::isKnownNegative` (`ValueTracking.cpp`).
pub fn is_known_negative<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    Ok(compute_known_bits(value, query)?.is_negative())
}

/// Return true when `value` is known strictly greater than zero.
///
/// Ports `llvm::isKnownPositive` (`ValueTracking.cpp`).
///
/// The right disjunct calls `is_known_non_zero`, which llvmkit answers from
/// known bits alone — the same source as the left disjunct. Upstream's
/// `isKnownNonZero` is a separate operator walk, so there the two differ. The
/// call is kept in the shape upstream wrote it rather than folded away: when
/// `is_known_non_zero` grows its own walk this becomes load-bearing with no
/// second edit here.
pub fn is_known_positive<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    if let Some(constant) = argument_constant(Some(value)) {
        return Ok(constant.is_strictly_positive());
    }
    let known = compute_known_bits(value, query)?;
    Ok(known.is_non_negative() && (known.is_non_zero() || is_known_non_zero(value, query)?))
}

/// Return true when every bit set in `mask` is known zero in `value`.
///
/// Ports `llvm::MaskedValueIsZero` (`ValueTracking.cpp`).
pub fn masked_value_is_zero<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    mask: &ApInt,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    let known = compute_known_bits(value, query)?;
    Ok(mask.is_subset_of(known.zero_mask()))
}

/// Classify `icmp <predicate> %x, <rhs>` as a test of `%x`'s sign bit.
///
/// Ports `llvm::isSignBitCheck` (`ValueTracking.cpp`). Upstream returns a
/// `bool` and writes the polarity through a `bool &TrueIfSigned`
/// out-parameter; llvmkit returns `Some(true_if_signed)` for a sign-bit check
/// and `None` otherwise, so the polarity is unreadable when the
/// classification failed rather than left at whatever the caller initialised.
pub fn is_sign_bit_check(predicate: IntPredicate, rhs: &ApInt) -> Option<bool> {
    match predicate {
        // True if LHS s< 0.
        IntPredicate::Slt => rhs.is_zero().then_some(true),
        // True if LHS s<= -1.
        IntPredicate::Sle => rhs.is_all_ones().then_some(true),
        // True if LHS s> -1.
        IntPredicate::Sgt => rhs.is_all_ones().then_some(false),
        // True if LHS s>= 0.
        IntPredicate::Sge => rhs.is_zero().then_some(false),
        // True if LHS u> RHS and RHS == sign-bit-mask - 1.
        IntPredicate::Ugt => rhs.is_max_signed_value().then_some(true),
        // True if LHS u>= RHS and RHS == sign-bit-mask (2^7, 2^15, 2^31, ...).
        IntPredicate::Uge => rhs.is_min_signed_value().then_some(true),
        // True if LHS u< RHS and RHS == sign-bit-mask.
        IntPredicate::Ult => rhs.is_min_signed_value().then_some(false),
        // True if LHS u<= RHS and RHS == sign-bit-mask - 1.
        IntPredicate::Ule => rhs.is_max_signed_value().then_some(false),
        IntPredicate::Eq | IntPredicate::Ne => None,
    }
}

/// Whether `value` satisfies upstream's `m_ZeroInt()`, and if so whether it is
/// a literal null rather than a lane pattern containing poison.
///
/// Ports the `cst_pred_ty<is_zero_int>` matcher together with the
/// `Constant::isNullValue` test its two callers pair it with. `Some(true)`
/// means matched *and* null; `Some(false)` means matched with at least one
/// poison lane standing in for a zero; `None` means no match.
fn zero_int_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<bool> {
    constant_int_predicate_matches(value, ApInt::is_zero)
        .then(|| Constant::try_from(value).is_ok_and(Constant::is_null_value))
}

/// Ports `cstval_pred_ty<Predicate, ConstantInt, /*AllowPoison=*/true>`'s
/// `match_impl` — `cst_pred_ty`, the matcher under `m_ZeroInt`, `m_AllOnes`
/// and their siblings — for `predicate` as the `isValue` test.
///
/// A `ConstantInt` answers its predicate. A vector constant answers through
/// its strict `getSplatValue()` when that is a `ConstantInt`, and otherwise,
/// when it is fixed-width, lane by lane: a `poison` lane is skipped, any other
/// lane must be a `ConstantInt` that satisfies the predicate, and at least one
/// lane must be one. Anything else, an array included, does not match: the
/// matcher looks through vectors only.
fn constant_int_predicate_matches<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    predicate: fn(&ApInt) -> bool,
) -> bool {
    // `if (const auto *CV = dyn_cast<ConstantVal>(V)) return
    // this->isValue(CV->getValue());`
    if let Some(constant) = argument_constant(Some(value)) {
        return predicate(&constant);
    }
    // `if (const auto *VTy = dyn_cast<VectorType>(V->getType())) { if (const
    // auto *C = dyn_cast<Constant>(V)) {`
    let Some((_, lanes, scalable)) = value.ty().data().as_vector() else {
        return false;
    };
    let Ok(constant) = Constant::try_from(value) else {
        return false;
    };
    // `if (const auto *CV = dyn_cast_or_null<ConstantVal>(C->getSplatValue()))
    // return this->isValue(CV->getValue());`
    if let Some(splat) = constant
        .splat_value(false)
        .and_then(|splat| argument_constant(Some(splat.as_erased())))
    {
        return predicate(&splat);
    }
    // Number of elements of a scalable vector unknown at compile time.
    if scalable {
        return false;
    }
    // Non-splat vector constant: check each element for a match. A vector
    // stored in one slot asks its one lane, which every lane is (D40).
    let mut has_non_poison_elements = false;
    for lane in 0..constant.lanes_to_ask(lanes.get()) {
        let Some(element) = constant.aggregate_element(lane) else {
            return false;
        };
        if is_poison(element) {
            continue;
        }
        match argument_constant(Some(element.as_erased())) {
            Some(element) if predicate(&element) => {}
            _ => return false,
        }
        has_non_poison_elements = true;
    }
    has_non_poison_elements
}

/// Ports `ap_match<APInt>::match`, the matcher under `m_APInt` (`allow_poison`
/// `false`) and `m_APIntAllowPoison` (`true`): a `ConstantInt`'s value, or a
/// vector constant's whose `getSplatValue(AllowPoison)` is a `ConstantInt`.
fn ap_int_match<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    allow_poison: bool,
) -> Option<ApInt> {
    if let Some(constant) = argument_constant(Some(value)) {
        return Some(constant);
    }
    if !value.ty().is_vector() {
        return None;
    }
    let splat = Constant::try_from(value).ok()?.splat_value(allow_poison)?;
    argument_constant(Some(splat.as_erased()))
}

/// Ports `api_pred_ty<Predicate>::match`, the matcher under `m_LowBitMask`
/// and its siblings: a `ConstantInt` that satisfies `predicate`, or a vector
/// constant whose `getSplatValue(/*AllowPoison=*/true)` is one.
fn ap_int_predicate_match<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    predicate: fn(&ApInt) -> bool,
) -> Option<ApInt> {
    if let Some(constant) = argument_constant(Some(value))
        && predicate(&constant)
    {
        return Some(constant);
    }
    if !value.ty().is_vector() {
        return None;
    }
    let splat = Constant::try_from(value).ok()?.splat_value(true)?;
    let splat = argument_constant(Some(splat.as_erased()))?;
    predicate(&splat).then_some(splat)
}

/// Ports `is_zero::match`, the matcher under `m_Zero()`: a constant that is
/// null, or that `cst_pred_ty<is_zero_int>` matches.
fn matches_zero<'ctx, B: ModuleBrand + 'ctx, C: Capability>(value: Value<'ctx, B, C>) -> bool {
    Constant::try_from(value).is_ok_and(|constant| {
        constant.is_null_value() || constant_int_predicate_matches(value, ApInt::is_zero)
    })
}

/// Whether the negating `sub` must carry `nsw`.
///
/// Spells upstream's `bool NeedNSW` (`isKnownNegation`). It sits adjacent to a
/// second, unrelated `bool` in that signature, so the sole llvmkit call site
/// read `is_known_negation(true_value, false_value, false, true)` — four
/// positional arguments, two of them indistinguishable to the compiler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NswRequirement {
    /// Upstream's `NeedNSW == true`.
    Required,
    /// Upstream's default.
    NotRequired,
}

/// Whether a subtrahend whose zero is a poison lane still counts.
///
/// Spells upstream's `bool AllowPoison`, which defaults to `true`: `m_Neg`
/// accepts such a zero and the `Zero->isNullValue()` check then filters it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoisonPolicy {
    /// Upstream's default, `AllowPoison == true`.
    Allow,
    /// Require a literal zero.
    Disallow,
}

/// Return true when `x` and `y` are provably negations of one another.
///
/// Ports `llvm::isKnownNegation(X, Y, bool NeedNSW, bool AllowPoison)`
/// (`ValueTracking.cpp`). The two `bool`s become [`NswRequirement`] and
/// [`PoisonPolicy`] — same logic, same branches, only the spelling differs.
pub fn is_known_negation<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    x: Value<'ctx, B, C>,
    y: Value<'ctx, B, C>,
    nsw: NswRequirement,
    poison: PoisonPolicy,
) -> bool {
    let need_nsw = matches!(nsw, NswRequirement::Required);
    let allow_poison = matches!(poison, PoisonPolicy::Allow);
    let is_negation_of = |x: Value<'ctx, B, C>, y: Value<'ctx, B, C>| -> bool {
        // `m_Neg(m_Specific(Y))` is `m_Sub(m_ZeroInt(), Y)`.
        let Some(InstructionKindData::Sub(data)) = instruction_kind(x) else {
            return false;
        };
        // boundary (F2): Task 27
        // `x` and `y` are the caller's two values; `x`'s operand is compared
        // with `y`'s slot as if they shared an arena.
        if data.rhs.get() != y.slot_trusting_same_module() {
            return false;
        }
        let Some(zero_is_null) = zero_int_constant(value_from_slot(x, data.lhs.get())) else {
            return false;
        };
        if need_nsw && !data.no_signed_wrap {
            return false;
        }
        allow_poison || zero_is_null
    };

    // X = -Y or Y = -X.
    if is_negation_of(x, y) || is_negation_of(y, x) {
        return true;
    }

    // X = sub (A, B), Y = sub (B, A), with `nsw` on both when required.
    let (Some(InstructionKindData::Sub(x_sub)), Some(InstructionKindData::Sub(y_sub))) =
        (instruction_kind(x), instruction_kind(y))
    else {
        return false;
    };
    if need_nsw && !(x_sub.no_signed_wrap && y_sub.no_signed_wrap) {
        return false;
    }
    x_sub.lhs.get() == y_sub.rhs.get() && x_sub.rhs.get() == y_sub.lhs.get()
}

/// Return true when `x` and `y` are provably inverse boolean conditions.
///
/// Ports `llvm::isKnownInversion` (`ValueTracking.cpp`).
pub fn is_known_inversion<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    x: Value<'ctx, B, C>,
    y: Value<'ctx, B, C>,
) -> bool {
    // X = icmp pred1 A, B and Y = icmp pred2 A, C — the second commutatively,
    // which swaps its predicate when A is on the right.
    let Some(InstructionKindData::Icmp(x_cmp)) = instruction_kind(x) else {
        return false;
    };
    let Some(InstructionKindData::Icmp(y_cmp)) = instruction_kind(y) else {
        return false;
    };
    let a = x_cmp.lhs.get();
    let b = x_cmp.rhs.get();
    let predicate1 = x_cmp.predicate;
    let (predicate2, c) = if y_cmp.lhs.get() == a {
        (y_cmp.predicate, y_cmp.rhs.get())
    } else if y_cmp.rhs.get() == a {
        (y_cmp.predicate.swapped(), y_cmp.lhs.get())
    } else {
        return false;
    };

    // They must both carry `samesign` or neither.
    if x_cmp.samesign != y_cmp.samesign {
        return false;
    }

    if b == c {
        return predicate1 == predicate2.inverse();
    }

    // Otherwise infer the relationship from the two constant right-hand sides.
    let (Some(rhs1), Some(rhs2)) = (
        argument_constant(Some(value_from_slot(x, b))),
        argument_constant(Some(value_from_slot(y, c))),
    ) else {
        return false;
    };

    // Sign bits of the two constants must match under `samesign`.
    if x_cmp.samesign && rhs1.is_negative() != rhs2.is_negative() {
        return false;
    }

    let range1 = ConstantRange::make_exact_icmp_region(predicate1, &rhs1);
    let range2 = ConstantRange::make_exact_icmp_region(predicate2, &rhs2);
    range1.inverse() == range2
}

/// Return true when every user of `instruction` compares it against zero.
///
/// Ports `llvm::isOnlyUsedInZeroComparison` (`ValueTracking.cpp`).
pub fn is_only_used_in_zero_comparison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    instruction: Value<'ctx, B, C>,
) -> bool {
    zero_comparison_users(instruction, |_| true)
}

/// Return true when every user of `instruction` compares it against zero with
/// an equality predicate.
///
/// Ports `llvm::isOnlyUsedInZeroEqualityComparison` (`ValueTracking.cpp`).
pub fn is_only_used_in_zero_equality_comparison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    instruction: Value<'ctx, B, C>,
) -> bool {
    zero_comparison_users(instruction, |predicate| {
        matches!(predicate, IntPredicate::Eq | IntPredicate::Ne)
    })
}

/// Shared body of the two zero-comparison predicates: a non-empty user list
/// whose every member is an `icmp` against zero accepted by `predicate_ok`.
fn zero_comparison_users<'ctx, B: ModuleBrand + 'ctx, C: Capability, F>(
    instruction: Value<'ctx, B, C>,
    predicate_ok: F,
) -> bool
where
    F: Fn(IntPredicate) -> bool,
{
    let Ok(users) = instruction.users() else {
        return false;
    };
    let mut users = users.peekable();
    if users.peek().is_none() {
        return false;
    }
    users.all(|user| {
        let user = user.to_erased();
        let Some(InstructionKindData::Icmp(cmp)) = instruction_kind(user) else {
            return false;
        };
        if !predicate_ok(cmp.predicate) {
            return false;
        }
        // `m_ICmp(m_Value(), m_Zero())` puts the zero on the right.
        argument_constant(Some(value_from_slot(user, cmp.rhs.get())))
            .is_some_and(|constant| constant.is_zero())
    })
}

/// Return true when `value` is known to be a power of two.
///
/// Ports `llvm::isKnownToBeAPowerOfTwo` (`ValueTracking.cpp`). `or_zero`
/// widens the claim to "a power of two, or zero".
///
/// Two of upstream's sources are not consulted, each because llvmkit does
/// not model the input rather than because the reasoning was skipped, and each
/// omission only makes the answer weaker: the `@llvm.assume` refinement (no
/// `AssumptionCache`) and the dominating-condition refinement (no
/// `DomConditionCache`).
pub fn is_known_to_be_a_power_of_two<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    or_zero: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    is_known_to_be_a_power_of_two_inner(value, or_zero, query, 0)
}

fn is_known_to_be_a_power_of_two_inner<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    or_zero: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<bool> {
    if let ValueKindData::Constant(_) = &value.data().kind {
        let Some(constant) = argument_constant(Some(value)) else {
            return Ok(false);
        };
        return Ok(if or_zero {
            constant.is_zero() || constant.is_power_of_2()
        } else {
            constant.is_power_of_2()
        });
    }

    // i1 is by definition a power of two or zero.
    if or_zero && value_bit_width(value, query.data_layout()) == Some(1) {
        return Ok(true);
    }

    let Some(kind) = instruction_kind(value) else {
        return Ok(false);
    };

    // `if (Q.CxtI && match(V, m_VScale()))` -- the presence of a
    // `vscale_range` attribute on the *context instruction's* function is
    // itself the proof, because the attribute indicates vscale is a
    // power of two.
    if let Some(context) = query.context_instruction()
        && is_vscale_call(value)
    {
        return Ok(enclosing_function(context)
            .is_some_and(|function| function_vscale_range(function.as_erased()).is_some()));
    }

    // `1 << X` is a power of two unless the one is shifted off the end, in
    // which case the result is poison rather than wrong.
    if let InstructionKindData::Shl(data) = kind
        && argument_is_const_one(Some(value_from_slot(value, data.lhs.get())))
    {
        return Ok(true);
    }
    // `(signmask) >>l X` likewise.
    if let InstructionKindData::Lshr(data) = kind
        && argument_constant(Some(value_from_slot(value, data.lhs.get())))
            .is_some_and(|constant| constant.is_sign_mask())
    {
        return Ok(true);
    }

    // The remaining tests all recurse.
    if depth >= query.max_depth() {
        return Ok(false);
    }
    let depth = depth + 1;
    let operand = |slot: &PublicationCell<ValueSlot>| value_from_slot(value, slot.get());
    let recurse = |operand: Value<'ctx, B, C>, or_zero: bool| {
        is_known_to_be_a_power_of_two_inner(operand, or_zero, query, depth)
    };

    match kind {
        InstructionKindData::Cast(data) => match data.kind {
            CastOpcode::Zext => recurse(value_from_slot(value, data.src.get()), or_zero),
            CastOpcode::Trunc => {
                Ok(or_zero && recurse(value_from_slot(value, data.src.get()), or_zero)?)
            }
            _ => Ok(false),
        },
        InstructionKindData::Shl(data) => {
            if or_zero
                || (query.uses_instruction_info() && (data.no_unsigned_wrap || data.no_signed_wrap))
            {
                recurse(operand(&data.lhs), or_zero)
            } else {
                Ok(false)
            }
        }
        InstructionKindData::Lshr(data) => {
            if or_zero || (query.uses_instruction_info() && data.is_exact) {
                recurse(operand(&data.lhs), or_zero)
            } else {
                Ok(false)
            }
        }
        InstructionKindData::Udiv(data) => {
            if query.uses_instruction_info() && data.is_exact {
                recurse(operand(&data.lhs), or_zero)
            } else {
                Ok(false)
            }
        }
        InstructionKindData::Mul(data) => Ok(recurse(operand(&data.rhs), or_zero)?
            && recurse(operand(&data.lhs), or_zero)?
            && (or_zero || is_known_non_zero(value, query)?)),
        InstructionKindData::And(data) => {
            // A power of two and'd with anything is a power of two or zero.
            if or_zero && (recurse(operand(&data.rhs), true)? || recurse(operand(&data.lhs), true)?)
            {
                return Ok(true);
            }
            // `X & (-X)` is always a power of two or zero.
            let lhs = operand(&data.lhs);
            let rhs = operand(&data.rhs);
            if is_negation_of_operand(lhs, rhs) || is_negation_of_operand(rhs, lhs) {
                return Ok(or_zero || is_known_non_zero(lhs, query)?);
            }
            Ok(false)
        }
        InstructionKindData::Add(data) => power_of_two_add(value, data, or_zero, query, depth),
        InstructionKindData::Select(data) => Ok(recurse(operand(&data.true_val), or_zero)?
            && recurse(operand(&data.false_val), or_zero)?),
        InstructionKindData::Phi(data) => power_of_two_phi(value, data, or_zero, query, depth),
        InstructionKindData::Call(_) | InstructionKindData::Invoke(_) => {
            power_of_two_intrinsic(value, or_zero, query, depth)
        }
        _ => Ok(false),
    }
}

/// `m_Neg(m_Specific(other))` restricted to what the `and` arm of
/// `isKnownToBeAPowerOfTwo` asks: is `candidate` the negation of `other`?
fn is_negation_of_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    candidate: Value<'ctx, B, C>,
    other: Value<'ctx, B, C>,
) -> bool {
    let Some(InstructionKindData::Sub(data)) = instruction_kind(candidate) else {
        return false;
    };
    data.rhs.get() == other.slot_trusting_same_module()
        && zero_int_constant(value_from_slot(candidate, data.lhs.get())).is_some()
}

/// The `Instruction::Add` arm of `isKnownToBeAPowerOfTwo`.
fn power_of_two_add<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &BinaryOpData,
    or_zero: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<bool> {
    let lhs = value_from_slot(value, data.lhs.get());
    let rhs = value_from_slot(value, data.rhs.get());

    let no_wrap = query.uses_instruction_info() && (data.no_unsigned_wrap || data.no_signed_wrap);

    // Adding a power-of-two or zero to the same power-of-two or zero yields
    // the original power-of-two, a larger power-of-two, or zero.
    if or_zero || no_wrap {
        if is_and_with_operand(lhs, rhs)
            && is_known_to_be_a_power_of_two_inner(rhs, or_zero, query, depth)?
        {
            return Ok(true);
        }
        if is_and_with_operand(rhs, lhs)
            && is_known_to_be_a_power_of_two_inner(lhs, or_zero, query, depth)?
        {
            return Ok(true);
        }

        let lhs_bits = compute_known_bits(lhs, query)?;
        let rhs_bits = compute_known_bits(rhs, query)?;
        // If i8 V is a power of two or zero:
        //   ZeroBits: 1 1 1 0 1 1 1 1
        //  ~ZeroBits: 0 0 0 1 0 0 0 0
        if lhs_bits
            .zero_mask()
            .bitand(rhs_bits.zero_mask())
            .not()
            .is_power_of_2()
        {
            // Without `or_zero` the result must not be zero, so one side has
            // to have a known one bit.
            if or_zero || !rhs_bits.one_mask().is_zero() || !lhs_bits.one_mask().is_zero() {
                return Ok(true);
            }
        }
    }

    // `lshr(UINT_MAX, Y) + 1` is a power of two (when the add is `nuw`) or zero.
    if or_zero || (query.uses_instruction_info() && data.no_unsigned_wrap) {
        let is_all_ones_lshr = |candidate: Value<'ctx, B, C>| {
            matches!(instruction_kind(candidate), Some(InstructionKindData::Lshr(shift))
                if argument_constant(Some(value_from_slot(candidate, shift.lhs.get())))
                    .is_some_and(|constant| constant.is_all_ones()))
        };
        if is_all_ones_lshr(lhs) && argument_is_const_one(Some(rhs)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `m_c_And(m_Specific(other), m_Value())` — is `candidate` an `and` with
/// `other` as one of its operands?
fn is_and_with_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    candidate: Value<'ctx, B, C>,
    other: Value<'ctx, B, C>,
) -> bool {
    matches!(instruction_kind(candidate), Some(InstructionKindData::And(data))
        if data.lhs.get() == other.slot_trusting_same_module()
            || data.rhs.get() == other.slot_trusting_same_module())
}

/// The `Instruction::PHI` arm of `isKnownToBeAPowerOfTwo`.
///
/// Upstream re-points the query's context instruction at each incoming block's
/// terminator before recursing; llvmkit does not model a per-edge context, so
/// that refinement is skipped exactly as the known-bits phi arm skips it. It
/// can only leave an answer weaker.
fn power_of_two_phi<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &PhiData,
    or_zero: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<bool> {
    if is_power_of_two_recurrence(value, data, or_zero, query, depth)? {
        return Ok(true);
    }

    // Recursion is limited to two levels so the search stays quadratic in the
    // operand count.
    let new_depth = depth.max(query.max_depth().saturating_sub(1));
    let incoming = data.incoming.borrow();
    for (operand, _) in incoming.iter() {
        // A value coming from the phi itself is a power of two by induction.
        if operand.get() == value.slot_trusting_same_module() {
            continue;
        }
        if !is_known_to_be_a_power_of_two_inner(
            value_from_slot(value, operand.get()),
            or_zero,
            query,
            new_depth,
        )? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Ports `isPowerOfTwoRecurrence` (`ValueTracking.cpp`).
fn is_power_of_two_recurrence<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &PhiData,
    or_zero: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<bool> {
    let Some(recurrence) = match_simple_recurrence(value, data, query.uses_instruction_info())
    else {
        return Ok(false);
    };
    let start = value_from_slot(value, recurrence.start);
    let step = value_from_slot(value, recurrence.step);

    // The initial value must be a power of two.
    if !is_known_to_be_a_power_of_two_inner(start, or_zero, query, depth)? {
        return Ok(false);
    }

    // Except for `mul`, the induction variable must be the left operand,
    // otherwise the step's value can be arbitrary.
    if recurrence.opcode != BinaryOpcode::Mul && !recurrence.phi_is_left_operand {
        return Ok(false);
    }

    let no_wrap = recurrence.no_unsigned_wrap || recurrence.no_signed_wrap;
    let start_is_power_of_two_constant = argument_constant(Some(start))
        .is_some_and(|constant| constant.is_power_of_2() && !constant.is_sign_mask());

    match recurrence.opcode {
        // Power of two is closed under multiplication.
        BinaryOpcode::Mul => Ok((or_zero || no_wrap)
            && is_known_to_be_a_power_of_two_inner(step, or_zero, query, depth)?),
        // A signed division's start must not be the sign mask, so being a
        // power of two is not enough — it has to be a constant one.
        BinaryOpcode::Sdiv if !start_is_power_of_two_constant => Ok(false),
        // The divisor must be a power of two. Without `or_zero` the induction
        // variable is only guaranteed non-zero when the division is exact.
        BinaryOpcode::Sdiv | BinaryOpcode::Udiv => Ok((or_zero || recurrence.is_exact)
            && is_known_to_be_a_power_of_two_inner(step, false, query, depth)?),
        BinaryOpcode::Shl => Ok(or_zero || no_wrap),
        BinaryOpcode::Ashr if !start_is_power_of_two_constant => Ok(false),
        BinaryOpcode::Ashr | BinaryOpcode::Lshr => Ok(or_zero || recurrence.is_exact),
        _ => Ok(false),
    }
}

/// The `Instruction::Call` / `Instruction::Invoke` arm of
/// `isKnownToBeAPowerOfTwo`.
fn power_of_two_intrinsic<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    or_zero: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<bool> {
    let (callee, arguments) = match instruction_kind(value) {
        Some(InstructionKindData::Call(data)) => (data.callee.get(), &data.args),
        Some(InstructionKindData::Invoke(data)) => (data.callee.get(), &data.args),
        _ => return Ok(false),
    };
    let Some(semantic) = intrinsic_semantic_for_callee(value, callee) else {
        return Ok(false);
    };
    let argument = |index: usize| {
        arguments
            .get(index)
            .map(|slot| value_from_slot(value, slot.get()))
    };

    match semantic {
        IntrinsicSemantic::Umax
        | IntrinsicSemantic::Smax
        | IntrinsicSemantic::Umin
        | IntrinsicSemantic::Smin => {
            let (Some(first), Some(second)) = (argument(0), argument(1)) else {
                return Ok(false);
            };
            Ok(
                is_known_to_be_a_power_of_two_inner(second, or_zero, query, depth)?
                    && is_known_to_be_a_power_of_two_inner(first, or_zero, query, depth)?,
            )
        }
        // bswap/bitreverse move bits around without changing how many are set.
        IntrinsicSemantic::Bswap | IntrinsicSemantic::BitReverse => {
            let Some(first) = argument(0) else {
                return Ok(false);
            };
            is_known_to_be_a_power_of_two_inner(first, or_zero, query, depth)
        }
        // When both inputs are the same value this is a rotate, and
        // `is_pow2(rotate(x, y)) == is_pow2(x)`.
        IntrinsicSemantic::Fshl | IntrinsicSemantic::Fshr => {
            let (Some(first), Some(second)) = (argument(0), argument(1)) else {
                return Ok(false);
            };
            if first.slot_trusting_same_module() != second.slot_trusting_same_module() {
                return Ok(false);
            }
            is_known_to_be_a_power_of_two_inner(first, or_zero, query, depth)
        }
        _ => Ok(false),
    }
}

/// The operand pair of a binary instruction with the given opcode.
fn binary_operands_of<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    opcode: BinaryOpcode,
) -> Option<(Value<'ctx, B, C>, Value<'ctx, B, C>)> {
    let (found, data) = instruction_kind(value).and_then(binary_operator_parts)?;
    (found == opcode).then(|| {
        (
            value_from_slot(value, data.lhs.get()),
            value_from_slot(value, data.rhs.get()),
        )
    })
}

/// Whether `value` matches upstream's `m_AllOnes()`.
///
/// Ports `cst_pred_ty<is_all_ones>`, which accepts a scalar `-1` *and* a
/// vector constant whose every lane is one or `poison`, at least one lane
/// being one — the form a vector `not` takes.
fn is_all_ones_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> bool {
    constant_int_predicate_matches(value, ApInt::is_all_ones)
}

/// `m_Not(V)`: `xor V, -1`, matched commutatively.
pub(crate) fn not_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<Value<'ctx, B, C>> {
    let (lhs, rhs) = binary_operands_of(value, BinaryOpcode::Xor)?;
    if is_all_ones_constant(rhs) {
        Some(lhs)
    } else if is_all_ones_constant(lhs) {
        Some(rhs)
    } else {
        None
    }
}

/// Every immediate value `value` could take, or `None` if that set cannot be
/// enumerated within `max_count`.
///
/// Ports `llvm::collectPossibleValues`, which walks back through `select` and
/// `phi` collecting the constants at the leaves. Upstream fills a caller-owned
/// set and returns whether the enumeration is *complete*; here the two are one
/// answer, because an incomplete set is exactly what a caller must not act on.
/// Its only in-tree caller (`SimplifyCFG`) passes a fresh set and reads the
/// bool first, so nothing is lost by not exposing the partial result.
///
/// `max_count` bounds the answer: reaching it is "incomplete", not an error.
/// Any leaf that is neither an immediate constant nor a `select`/`phi` — an
/// argument, a load, an `add` — makes the set unenumerable, which is also
/// `None`. When `allow_undef_or_poison` is false, a constant that is not
/// provably neither also gives up.
///
/// Upstream's `m_ImmConstant` is "a constant that is not, and does not
/// contain, a `ConstantExpr`", or a vector whose splat value is one
/// (`is_immediate_constant`).
pub fn collect_possible_values<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    max_count: usize,
    allow_undef_or_poison: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<Option<Vec<Value<'ctx, B, C>>>> {
    let mut state = PossibleValues {
        constants: Vec::new(),
        visited: HashSet::new(),
        worklist: Vec::new(),
        max_count,
        allow_undef_or_poison,
    };

    if !state.push(value, query)? {
        return Ok(None);
    }
    while let Some(current) = state.worklist.pop() {
        match instruction_kind(current) {
            Some(InstructionKindData::Select(data)) => {
                let true_value = value_from_slot(current, data.true_val.get());
                let false_value = value_from_slot(current, data.false_val.get());
                if !state.push(true_value, query)? || !state.push(false_value, query)? {
                    return Ok(None);
                }
            }
            Some(InstructionKindData::Phi(data)) => {
                // Read the operands out before pushing: `push` walks the
                // module, and holding the `RefCell` borrow across it would
                // outlast what this loop needs.
                let incomings: Vec<ValueSlot> = data
                    .incoming
                    .borrow()
                    .iter()
                    .map(|(incoming, _)| incoming.get())
                    .collect();
                for incoming in incomings {
                    let incoming = value_from_slot(current, incoming);
                    // Upstream's fast path for a recurrence phi: an operand
                    // that is the phi itself adds nothing.
                    if incoming == current {
                        continue;
                    }
                    if !state.push(incoming, query)? {
                        return Ok(None);
                    }
                }
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(state.constants))
}

/// The running state of [`collect_possible_values`] — upstream's `Constants`,
/// `Visited` and `Worklist` locals, plus the two bounds its `Push` lambda
/// closes over.
struct PossibleValues<'ctx, B: ModuleBrand, C: Capability> {
    constants: Vec<Value<'ctx, B, C>>,
    visited: HashSet<ValueSlot>,
    worklist: Vec<Value<'ctx, B, C>>,
    max_count: usize,
    allow_undef_or_poison: bool,
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> PossibleValues<'ctx, B, C> {
    /// Ports the `Push` lambda. `false` is upstream's "give up".
    fn push<'a>(
        &mut self,
        value: Value<'ctx, B, C>,
        query: &ValueTrackingQuery<'a, 'ctx, B>,
    ) -> IrResult<bool> {
        if is_immediate_constant(value) {
            if !self.allow_undef_or_poison && !is_known_not_undef_or_poison(value, query)? {
                return Ok(false);
            }
            // Check membership first, so a repeat does not spend a slot.
            if self.constants.contains(&value) {
                return Ok(true);
            }
            if self.constants.len() == self.max_count {
                return Ok(false);
            }
            self.constants.push(value);
            return Ok(true);
        }
        if matches!(value.data().kind, ValueKindData::Instruction(_)) {
            if self.visited.insert(value.slot_trusting_same_module()) {
                self.worklist.push(value);
            }
            return Ok(true);
        }
        Ok(false)
    }
}

/// Whether `value` is an immediate constant — upstream's `m_ImmConstant`,
/// `immconstant_ty::isImmConstant` (`PatternMatch.h`), arm by arm: a
/// `Constant` that is no `ConstantExpr` and does not contain one
/// (`Constant::containsConstantExpression`, which looks only at a fixed
/// vector's lanes), or a vector whose `getSplatValue(/*AllowPoison=*/true)`
/// is such a constant. A global value is a `Constant` and qualifies; a
/// scalable splat is upstream's `shufflevector` expression and qualifies
/// through its splat value.
fn is_immediate_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> bool {
    let Ok(constant) = Constant::try_from(value) else {
        return false;
    };
    let expression_free = |constant: Constant<'ctx, B, C>| {
        !matches!(constant.kind(), ConstantKind::Expr(_)) && !contains_constant_expression(constant)
    };
    if expression_free(constant) {
        return true;
    }
    constant.ty().is_vector() && constant.splat_value(true).is_some_and(expression_free)
}

/// The inner value `X` of an expression `f(X)` that is zero exactly when `X`
/// is, or `None` if `value` is not of that form.
///
/// Ports `llvm::stripNullTest`, which recognises one shape:
///
/// ```text
/// (X >> C1) or/add zext(X & mask(C2) != 0)
/// ```
///
/// where `mask(C2)` is a low-bit mask whose population count is `C1`. The
/// shift carries every bit at or above `C1`, and the compare folds the `C1`
/// bits below it into a single "any of them set" flag, so between them the two
/// operands are non-zero exactly when some bit of `X` is. The `or` and `add`
/// spellings agree because the two operands share no set bit.
///
/// Upstream answers a null `Value *` for no match, which is the `None` here.
pub fn strip_null_test<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<Value<'ctx, B, C>> {
    // Upstream's `m_c_BinOp` is guarded by an opcode check for `add` or `or`.
    let data = match instruction_kind(value)? {
        InstructionKindData::Add(data) | InstructionKindData::Or(data) => data,
        _ => return None,
    };
    let lhs = value_from_slot(value, data.lhs.get());
    let rhs = value_from_slot(value, data.rhs.get());
    // `m_c_BinOp` matches either operand order.
    null_test_operands(lhs, rhs).or_else(|| null_test_operands(rhs, lhs))
}

/// One operand order of [`strip_null_test`]'s commutative match: `shifted` as
/// `lshr X, C1` and `flag` as `zext(icmp ne (and X, mask(C2)), 0)`.
fn null_test_operands<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    shifted: Value<'ctx, B, C>,
    flag: Value<'ctx, B, C>,
) -> Option<Value<'ctx, B, C>> {
    // m_LShr(m_Value(X), m_APInt(C1)), whose splat forbids poison.
    let (base, shift_amount) = binary_operands_of(shifted, BinaryOpcode::Lshr)?;
    let shift_amount = ap_int_match(shift_amount, false)?;

    // m_ZExt(m_SpecificICmp(ICMP_NE, .., m_Zero()))
    let compare = zext_source(flag)?;
    let InstructionKindData::Icmp(compare_data) = instruction_kind(compare)? else {
        return None;
    };
    if compare_data.predicate != IntPredicate::Ne {
        return None;
    }
    let masked = value_from_slot(compare, compare_data.lhs.get());
    let zero = value_from_slot(compare, compare_data.rhs.get());
    if !matches_zero(zero) {
        return None;
    }

    // m_And(m_Deferred(X), m_LowBitMask(C2)), whose splat allows poison.
    let (masked_base, mask) = binary_operands_of(masked, BinaryOpcode::And)?;
    if masked_base != base {
        return None;
    }
    let mask = ap_int_predicate_match(mask, ApInt::is_mask)?;

    // `C2->popcount() == C1->getZExtValue()`. Upstream's `getZExtValue`
    // asserts the shift fits in 64 bits; comparing at the shift's own width
    // is the same test without the precondition, since a population count
    // never exceeds a bit width.
    let popcount = ApInt::from_words(shift_amount.bit_width(), &[u64::from(mask.popcount())]);
    shift_amount.eq_ap_int(&popcount).then_some(base)
}

/// The source of a `zext`, matching upstream's `m_ZExt`.
fn zext_source<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<Value<'ctx, B, C>> {
    match instruction_kind(value)? {
        InstructionKindData::Cast(data) if data.kind == CastOpcode::Zext => {
            Some(value_from_slot(value, data.src.get()))
        }
        _ => None,
    }
}

/// The source of a `zext` or `sext`, matching upstream's `m_ZExtOrSExt`.
fn zext_or_sext_source<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<Value<'ctx, B, C>> {
    match instruction_kind(value)? {
        InstructionKindData::Cast(data)
            if matches!(data.kind, CastOpcode::Zext | CastOpcode::Sext) =>
        {
            Some(value_from_slot(value, data.src.get()))
        }
        _ => None,
    }
}

/// Return true when `lhs` and `rhs` provably have no bit set in common.
///
/// Ports `llvm::haveNoCommonBitsSet` (`ValueTracking.cpp`), including the
/// `haveNoCommonBitsSetSpecialCases` patterns tried in both operand orders.
///
/// The special cases are each gated on the operand being known not-undef.
/// llvmkit's `is_known_not_undef` does not yet consult UB reachability or
/// assumptions, so it proves less than upstream's; the effect here is that a
/// pattern upstream accepts may fall through to the plain known-bits test.
/// That answers `false` where upstream answers `true` — a missed fact, never a
/// wrong one.
pub fn have_no_common_bits_set<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    if have_no_common_bits_set_special_cases(lhs, rhs, query)?
        || have_no_common_bits_set_special_cases(rhs, lhs, query)?
    {
        return Ok(true);
    }
    let lhs_bits = compute_known_bits(lhs, query)?;
    let rhs_bits = compute_known_bits(rhs, query)?;
    Ok(KnownBits::have_no_common_bits_set(&lhs_bits, &rhs_bits))
}

/// Ports `haveNoCommonBitsSetSpecialCases`. Called once per operand order.
fn have_no_common_bits_set_special_cases<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    let and_pair = |value: Value<'ctx, B, C>| binary_operands_of(value, BinaryOpcode::And);

    // Look for an inverted mask: (X & ~M) op (Y & M).
    if let Some((left_a, left_b)) = and_pair(lhs) {
        for masked in [left_a, left_b] {
            let Some(mask) = not_operand(masked) else {
                continue;
            };
            let Some((right_a, right_b)) = and_pair(rhs) else {
                continue;
            };
            // boundary (F2): Task 27
            // One side of the caller's `lhs` / `rhs` pair against the other.
            if (right_a.slot_trusting_same_module() == mask.slot_trusting_same_module()
                || right_b.slot_trusting_same_module() == mask.slot_trusting_same_module())
                && is_known_not_undef(mask, query)?
            {
                return Ok(true);
            }
        }
    }

    // X op (Y & ~X).
    if let Some((right_a, right_b)) = and_pair(rhs) {
        for side in [right_a, right_b] {
            // boundary (F2): Task 27
            if not_operand(side).is_some_and(|inner| {
                inner.slot_trusting_same_module() == lhs.slot_trusting_same_module()
            }) && is_known_not_undef(lhs, query)?
            {
                return Ok(true);
            }
        }
    }

    // X op ((X & Y) ^ Y) — the canonical form of the previous pattern for a
    // constant Y.
    if let Some((xor_a, xor_b)) = binary_operands_of(rhs, BinaryOpcode::Xor) {
        for (anded, deferred) in [(xor_a, xor_b), (xor_b, xor_a)] {
            let Some((and_a, and_b)) = and_pair(anded) else {
                continue;
            };
            // boundary (F2): Task 27
            let matches_shape = (and_a.slot_trusting_same_module()
                == lhs.slot_trusting_same_module()
                && and_b.slot_trusting_same_module() == deferred.slot_trusting_same_module())
                || (and_b.slot_trusting_same_module() == lhs.slot_trusting_same_module()
                    && and_a.slot_trusting_same_module() == deferred.slot_trusting_same_module());
            if matches_shape
                && is_known_not_undef(lhs, query)?
                && is_known_not_undef(deferred, query)?
            {
                return Ok(true);
            }
        }
    }

    // Peek through extends to find a `not` of the other side: (ext Y) op ext(~Y).
    if let Some(extended) = zext_or_sext_source(lhs)
        && let Some(right_source) = zext_or_sext_source(rhs)
        // boundary (F2): Task 27
            && not_operand(right_source).is_some_and(|inner| {
                inner.slot_trusting_same_module() == extended.slot_trusting_same_module()
            })
        && is_known_not_undef(extended, query)?
    {
        return Ok(true);
    }

    // Look for: (A & B) op ~(A | B).
    if let Some((a, b)) = and_pair(lhs)
        && let Some(negated) = not_operand(rhs)
        && let Some((or_a, or_b)) = binary_operands_of(negated, BinaryOpcode::Or)
        // boundary (F2): Task 27
            && ((or_a.slot_trusting_same_module() == a.slot_trusting_same_module()
                && or_b.slot_trusting_same_module() == b.slot_trusting_same_module())
            || (or_b.slot_trusting_same_module() == a.slot_trusting_same_module()
                    && or_a.slot_trusting_same_module() == b.slot_trusting_same_module()))
        && is_known_not_undef(a, query)?
        && is_known_not_undef(b, query)?
    {
        return Ok(true);
    }

    // Look for: (X << V) op (Y >> (BitWidth - V)), or the same with the two
    // shift directions exchanged.
    Ok(
        complementary_shift_pair(lhs, rhs, BinaryOpcode::Lshr, BinaryOpcode::Shl, query)
            || complementary_shift_pair(lhs, rhs, BinaryOpcode::Shl, BinaryOpcode::Lshr, query),
    )
}

/// One half of the shift pattern above: `lhs` shifts by `V` in `lhs_opcode`'s
/// direction while `rhs` shifts by `R - V` in the other, with `R` at least the
/// scalar bit width.
fn complementary_shift_pair<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    lhs_opcode: BinaryOpcode,
    rhs_opcode: BinaryOpcode,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> bool {
    let Some((_, rhs_amount)) = binary_operands_of(rhs, rhs_opcode) else {
        return false;
    };
    let Some((total, shift)) = binary_operands_of(rhs_amount, BinaryOpcode::Sub) else {
        return false;
    };
    let Some(total) = argument_constant(Some(total)) else {
        return false;
    };
    let Some((_, lhs_amount)) = binary_operands_of(lhs, lhs_opcode) else {
        return false;
    };
    // boundary (F2): Task 27
    if lhs_amount.slot_trusting_same_module() != shift.slot_trusting_same_module() {
        return false;
    }
    let Some(width) = value_bit_width(lhs, query.data_layout()) else {
        return false;
    };
    total.uge(&ApInt::from_words(total.bit_width(), &[u64::from(width)]))
}

/// Return true when `v1` and `v2` are provably different values.
///
/// Ports `llvm::isKnownNonEqual` (`ValueTracking.cpp`).
///
/// Two of upstream's arms are **not** ported, each because it reads something
/// llvmkit does not model, and each omission only makes the answer weaker:
/// `isNonEqualPointersWithRecursiveGEP` (needs
/// `stripAndAccumulateInBoundsConstantOffsets`) and `isKnownNonEqualFromContext`
/// (needs an `AssumptionCache`).
pub fn is_known_non_equal<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    v1: Value<'ctx, B, C>,
    v2: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    is_known_non_equal_inner(v1, v2, query, 0)
}

fn is_known_non_equal_inner<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    v1: Value<'ctx, B, C>,
    v2: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<bool> {
    // boundary (F2): Task 27
    // The caller's two values: a same-numbered slot from another module reads
    // as the same value.
    if v1.slot_trusting_same_module() == v2.slot_trusting_same_module() {
        return Ok(false);
    }
    // Casts are not looked through.
    // boundary (F2): Task 27
    if v1.ty().slot_trusting_same_module() != v2.ty().slot_trusting_same_module() {
        return Ok(false);
    }
    if depth >= query.max_depth() {
        return Ok(false);
    }

    // Recurse through exactly one operand when the operation is invertible —
    // 1-to-1, mapping every input to exactly one output — because then the two
    // results are equal exactly when that operand pair is.
    if let Some((first, second)) = invertible_operands(v1, v2) {
        return is_known_non_equal_inner(first, second, query, depth + 1);
    }
    if let (Some(InstructionKindData::Phi(p1)), Some(InstructionKindData::Phi(p2))) =
        (instruction_kind(v1), instruction_kind(v2))
        && non_equal_phis(v1, p1, v2, p2, query, depth)?
    {
        return Ok(true);
    }

    if modifying_binop_of_non_zero(v1, v2, query)? || modifying_binop_of_non_zero(v2, v1, query)? {
        return Ok(true);
    }
    if non_equal_scaled(v1, v2, BinaryOpcode::Mul, query)?
        || non_equal_scaled(v2, v1, BinaryOpcode::Mul, query)?
    {
        return Ok(true);
    }
    if non_equal_scaled(v1, v2, BinaryOpcode::Shl, query)?
        || non_equal_scaled(v2, v1, BinaryOpcode::Shl, query)?
    {
        return Ok(true);
    }

    // Are any known bits in V1 contradictory to known bits in V2? If V1 has a
    // known zero where V2 has a known one, they cannot be equal.
    if matches!(
        v1.ty().kind(),
        TypeKind::Integer { .. } | TypeKind::FixedVector | TypeKind::ScalableVector
    ) {
        let known1 = compute_known_bits(v1, query)?;
        if !known1.is_unknown() {
            let known2 = compute_known_bits(v2, query)?;
            if known1.zero_mask().intersects(known2.one_mask())
                || known2.zero_mask().intersects(known1.one_mask())
            {
                return Ok(true);
            }
        }
    }

    if non_equal_select(v1, v2, query, depth)? || non_equal_select(v2, v1, query, depth)? {
        return Ok(true);
    }

    // `ptrtoint`s are non-equal when their pointers are, provided the integer
    // is exactly pointer-sized (upstream's `m_PtrToIntSameSize`).
    if let (Some(p1), Some(p2)) = (
        ptr_to_int_same_size(v1, query),
        ptr_to_int_same_size(v2, query),
    ) {
        return is_known_non_equal_inner(p1, p2, query, depth + 1);
    }

    Ok(false)
}

/// Ports `getInvertibleOperands`: when `v1` and `v2` are the same invertible
/// function, the operand pair whose equality decides theirs.
fn invertible_operands<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    v1: Value<'ctx, B, C>,
    v2: Value<'ctx, B, C>,
) -> Option<(Value<'ctx, B, C>, Value<'ctx, B, C>)> {
    let kind1 = instruction_kind(v1)?;
    let kind2 = instruction_kind(v2)?;
    let operand = |value: Value<'ctx, B, C>, slot: ValueSlot| value_from_slot(value, slot);

    match (kind1, kind2) {
        // `or disjoint` behaves as `add`; a plain `or` is not invertible.
        (InstructionKindData::Or(a), InstructionKindData::Or(b)) if a.disjoint && b.disjoint => {
            invertible_commutative(v1, a, v2, b)
        }
        (InstructionKindData::Xor(a), InstructionKindData::Xor(b))
        | (InstructionKindData::Add(a), InstructionKindData::Add(b)) => {
            invertible_commutative(v1, a, v2, b)
        }
        (InstructionKindData::Sub(a), InstructionKindData::Sub(b)) => {
            if a.lhs.get() == b.lhs.get() {
                Some((operand(v1, a.rhs.get()), operand(v2, b.rhs.get())))
            } else if a.rhs.get() == b.rhs.get() {
                Some((operand(v1, a.lhs.get()), operand(v2, b.lhs.get())))
            } else {
                None
            }
        }
        // `A * B == (A * B) mod 2^N`, so a multiply is invertible when both
        // sides are no-wrap and the shared multiplier is a non-zero constant.
        (InstructionKindData::Mul(a), InstructionKindData::Mul(b)) => {
            if !no_wrap_pair(a, b) {
                return None;
            }
            let shared = a.rhs.get() == b.rhs.get();
            let non_zero_constant = argument_constant(Some(operand(v1, a.rhs.get())))
                .is_some_and(|constant| !constant.is_zero());
            (shared && non_zero_constant)
                .then(|| (operand(v1, a.lhs.get()), operand(v2, b.lhs.get())))
        }
        // As multiplies, minus the non-zero check: a shift always scales by a
        // non-zero factor.
        (InstructionKindData::Shl(a), InstructionKindData::Shl(b)) => {
            if !no_wrap_pair(a, b) {
                return None;
            }
            (a.rhs.get() == b.rhs.get())
                .then(|| (operand(v1, a.lhs.get()), operand(v2, b.lhs.get())))
        }
        (InstructionKindData::Ashr(a), InstructionKindData::Ashr(b))
        | (InstructionKindData::Lshr(a), InstructionKindData::Lshr(b)) => {
            if !(a.is_exact && b.is_exact) {
                return None;
            }
            (a.rhs.get() == b.rhs.get())
                .then(|| (operand(v1, a.lhs.get()), operand(v2, b.lhs.get())))
        }
        (InstructionKindData::Cast(a), InstructionKindData::Cast(b))
            if a.kind == b.kind && matches!(a.kind, CastOpcode::Sext | CastOpcode::Zext) =>
        {
            let source1 = operand(v1, a.src.get());
            let source2 = operand(v2, b.src.get());
            // boundary (F2): Task 27
            (source1.ty().slot_trusting_same_module() == source2.ty().slot_trusting_same_module())
                .then_some((source1, source2))
        }
        (InstructionKindData::Phi(p1), InstructionKindData::Phi(p2)) => {
            invertible_recurrences(v1, p1, v2, p2)
        }
        _ => None,
    }
}

/// The commutative arm of `getInvertibleOperands` (`or disjoint` / `xor` /
/// `add`): whichever operand of `v2` matches one of `v1`'s pins the other pair.
fn invertible_commutative<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    v1: Value<'ctx, B, C>,
    a: &BinaryOpData,
    v2: Value<'ctx, B, C>,
    b: &BinaryOpData,
) -> Option<(Value<'ctx, B, C>, Value<'ctx, B, C>)> {
    for (pinned, other) in [(a.lhs.get(), a.rhs.get()), (a.rhs.get(), a.lhs.get())] {
        if b.lhs.get() == pinned {
            return Some((value_from_slot(v1, other), value_from_slot(v2, b.rhs.get())));
        }
        if b.rhs.get() == pinned {
            return Some((value_from_slot(v1, other), value_from_slot(v2, b.lhs.get())));
        }
    }
    None
}

/// Both operators carry `nuw`, or both carry `nsw`.
fn no_wrap_pair(a: &BinaryOpData, b: &BinaryOpData) -> bool {
    (a.no_unsigned_wrap && b.no_unsigned_wrap) || (a.no_signed_wrap && b.no_signed_wrap)
}

/// The `Instruction::PHI` arm of `getInvertibleOperands`: two recurrences in
/// the same block whose increments are a single invertible function of the
/// start values.
fn invertible_recurrences<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    v1: Value<'ctx, B, C>,
    p1: &PhiData,
    v2: Value<'ctx, B, C>,
    p2: &PhiData,
) -> Option<(Value<'ctx, B, C>, Value<'ctx, B, C>)> {
    if parent_block(v1)? != parent_block(v2)? {
        return None;
    }
    let recurrence1 = match_simple_recurrence(v1, p1, true)?;
    let recurrence2 = match_simple_recurrence(v2, p2, true)?;
    let (first, second) = invertible_operands(
        value_from_slot(v1, recurrence1.increment),
        value_from_slot(v2, recurrence2.increment),
    )?;

    // Mutually defined recurrences are not reasoned about: the pair the
    // increments reduce to has to be the two phis themselves.
    // boundary (F2): Task 27
    if first.slot_trusting_same_module() != v1.slot_trusting_same_module()
        || second.slot_trusting_same_module() != v2.slot_trusting_same_module()
    {
        return None;
    }
    Some((
        value_from_slot(v1, recurrence1.start),
        value_from_slot(v2, recurrence2.start),
    ))
}

/// The block an instruction belongs to.
pub(crate) fn parent_block<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<ValueSlot> {
    match &value.data().kind {
        ValueKindData::Instruction(inst) => inst.parent.get(),
        _ => None,
    }
}

/// Ports `isNonEqualPHIs`.
fn non_equal_phis<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    v1: Value<'ctx, B, C>,
    p1: &PhiData,
    v2: Value<'ctx, B, C>,
    p2: &PhiData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<bool> {
    if parent_block(v1) != parent_block(v2) {
        return Ok(false);
    }
    let incoming1 = p1.incoming.borrow();
    let incoming2 = p2.incoming.borrow();
    let mut visited: HashSet<ValueSlot> = HashSet::new();
    let mut used_full_recursion = false;
    for (operand1, block) in incoming1.iter() {
        // Blocks already dealt with are not reprocessed.
        if !visited.insert(*block) {
            continue;
        }
        let Some((operand2, _)) = incoming2.iter().find(|(_, other)| other == block) else {
            return Ok(false);
        };
        let value1 = value_from_slot(v1, operand1.get());
        let value2 = value_from_slot(v2, operand2.get());
        if let (Some(c1), Some(c2)) = (
            argument_constant(Some(value1)),
            argument_constant(Some(value2)),
        ) && !c1.eq_ap_int(&c2)
        {
            continue;
        }

        // Only one pair of phi operands is allowed to recurse fully.
        if used_full_recursion {
            return Ok(false);
        }
        if !is_known_non_equal_inner(value1, value2, query, depth + 1)? {
            return Ok(false);
        }
        used_full_recursion = true;
    }
    Ok(true)
}

/// Ports `isModifyingBinopOfNonZero`: `v1 == (binop v2, X)` with `X` non-zero,
/// for the binops where that implies `v1 != v2`.
///
/// Upstream recurses into `isKnownNonZero` at `Depth + 1`. llvmkit's
/// `is_known_non_zero` answers from known bits and carries no depth of its own,
/// so there is nothing to thread; the recursion it would bound happens inside
/// `compute_known_bits`, which has its own limit.
fn modifying_binop_of_non_zero<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    v1: Value<'ctx, B, C>,
    v2: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    let Some(kind) = instruction_kind(v1) else {
        return Ok(false);
    };
    let data = match kind {
        InstructionKindData::Or(data) if data.disjoint => data,
        InstructionKindData::Xor(data) | InstructionKindData::Add(data) => data,
        _ => return Ok(false),
    };
    // boundary (F2): Task 27
    let v2_slot = v2.slot_trusting_same_module();
    let other = if v2_slot == data.lhs.get() {
        data.rhs.get()
    } else if v2_slot == data.rhs.get() {
        data.lhs.get()
    } else {
        return Ok(false);
    };
    is_known_non_zero(value_from_slot(v1, other), query)
}

/// Ports `isNonEqualMul` and `isNonEqualShl`, which differ only in opcode and
/// in whether the constant may be one: `v2 == v1 * C` (or `v1 << C`) with `v1`
/// non-zero, `C` non-trivial, and the operation no-wrap.
///
/// The depth note on `modifying_binop_of_non_zero` applies here too.
fn non_equal_scaled<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    v1: Value<'ctx, B, C>,
    v2: Value<'ctx, B, C>,
    opcode: BinaryOpcode,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    let Some((found, data)) = instruction_kind(v2).and_then(binary_operator_parts) else {
        return Ok(false);
    };
    // boundary (F2): Task 27
    if found != opcode || data.lhs.get() != v1.slot_trusting_same_module() {
        return Ok(false);
    }
    if !(data.no_unsigned_wrap || data.no_signed_wrap) {
        return Ok(false);
    }
    let Some(constant) = argument_constant(Some(value_from_slot(v2, data.rhs.get()))) else {
        return Ok(false);
    };
    // A shift by zero is the identity, and so is a multiply by one.
    if constant.is_zero() || (opcode == BinaryOpcode::Mul && constant.is_one()) {
        return Ok(false);
    }
    is_known_non_zero(v1, query)
}

/// Ports `isNonEqualSelect`.
fn non_equal_select<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    v1: Value<'ctx, B, C>,
    v2: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<bool> {
    let Some(InstructionKindData::Select(s1)) = instruction_kind(v1) else {
        return Ok(false);
    };
    let true1 = value_from_slot(v1, s1.true_val.get());
    let false1 = value_from_slot(v1, s1.false_val.get());

    if let Some(InstructionKindData::Select(s2)) = instruction_kind(v2)
        && s1.cond.get() == s2.cond.get()
    {
        return Ok(is_known_non_equal_inner(
            true1,
            value_from_slot(v2, s2.true_val.get()),
            query,
            depth + 1,
        )? && is_known_non_equal_inner(
            false1,
            value_from_slot(v2, s2.false_val.get()),
            query,
            depth + 1,
        )?);
    }
    Ok(is_known_non_equal_inner(true1, v2, query, depth + 1)?
        && is_known_non_equal_inner(false1, v2, query, depth + 1)?)
}

/// Ports `m_PtrToIntSameSize`: a `ptrtoint` whose result width equals the
/// pointer's index width, returning the pointer operand.
fn ptr_to_int_same_size<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> Option<Value<'ctx, B, C>> {
    let InstructionKindData::Cast(data) = instruction_kind(value)? else {
        return None;
    };
    if data.kind != CastOpcode::PtrToInt {
        return None;
    }
    let pointer = value_from_slot(value, data.src.get());
    let address_space = pointer_addr_space(pointer.ty())?;
    let result_width = value_bit_width(value, query.data_layout())?;
    (result_width == query.data_layout().pointer_size_in_bits(address_space)).then_some(pointer)
}

// --------------------------------------------------------------------------
// Context-dependent known bits
// --------------------------------------------------------------------------

/// A condition a caller wants assumed while a query runs, together with the
/// values it constrains.
///
/// Ports `llvm::CondContext` (`SimplifyQuery.h`). Upstream leaves
/// `AffectedValues` for the caller to fill; [`Self::new`] fills it by running
/// [`find_values_affected_by_condition`], which is what upstream's callers do
/// immediately after constructing one.
///
/// Like the [`ValueTrackingQuery`] it is attached to, it only reads its
/// condition, so it keeps it at [`ReadOnly`] whatever capability it arrives at.
#[derive(Branded)]
#[branded(Debug)]
pub struct CondContext<'ctx, B: ModuleBrand> {
    condition: Value<'ctx, B, ReadOnly>,
    invert: bool,
    affected_values: HashSet<ValueSlot>,
}

impl<'ctx, B: ModuleBrand + 'ctx> CondContext<'ctx, B> {
    /// Assume `condition` holds, and index the values it constrains.
    pub fn new<C: Capability>(condition: Value<'ctx, B, C>) -> Self {
        let condition = condition.read_only();
        let mut affected_values = HashSet::new();
        find_values_affected_by_condition(condition, false, |affected| {
            affected_values.insert(affected.slot_trusting_same_module());
        });
        Self {
            condition,
            invert: false,
            affected_values,
        }
    }

    /// Assume the condition is *false* rather than true. Ports the `Invert`
    /// field, which upstream sets after construction.
    #[must_use]
    pub fn inverted(mut self) -> Self {
        self.invert = !self.invert;
        self
    }

    /// The condition being assumed.
    pub fn condition(&self) -> Value<'ctx, B, ReadOnly> {
        self.condition
    }

    /// Whether the condition is assumed false.
    pub fn is_inverted(&self) -> bool {
        self.invert
    }

    /// Whether `value` is one of the values the condition constrains.
    pub fn affects<C: Capability>(&self, value: Value<'ctx, B, C>) -> bool {
        // boundary (F2): Task 27
        // A caller's value against the set this condition's own module filled.
        self.affected_values
            .contains(&value.slot_trusting_same_module())
    }
}

/// The dominating-condition loop shared by computeKnownBitsFromContext and
/// computeKnownFPClassFromContext. Visit each dominating branch condition
/// with the truth value of its edge. Both endpoints and the context must
/// come from the same tree before comparing their block slots.
fn fold_dominating_conditions<'ctx, B: ModuleBrand + 'ctx, T>(
    value: Value<'ctx, B, ReadOnly>,
    context: Value<'ctx, B, ReadOnly>,
    cache: &DomConditionCache,
    tree: &DominatorTree,
    mut known: T,
    mut refine: impl FnMut(T, Value<'ctx, B, ReadOnly>, bool) -> T,
) -> T {
    let Some(context_block) = tree.context_block(context, value.module.id()) else {
        return known;
    };
    for branch in cache.live_branches(value) {
        // The cache already checked the live branch in value's module.
        let Some(position) = tree.instruction_position(branch.slot_trusting_same_module()) else {
            continue;
        };
        if parent_block(branch) != Some(position.block) {
            continue;
        }
        let Some(InstructionKindData::Br(data)) = instruction_kind(branch) else {
            continue;
        };
        let (condition, then_block, else_block) = match &*data.kind.borrow() {
            BranchKind::Unconditional(_) => continue,
            BranchKind::Conditional {
                cond,
                then_bb,
                else_bb,
            } => (cond.get(), *then_bb, *else_bb),
        };
        let condition = value_from_slot(branch, condition);
        for (successor, is_true) in [(then_block, true), (else_block, false)] {
            if tree.dominates_edge_slots(position.block, successor, context_block) {
                known = refine(known, condition, is_true);
            }
        }
    }
    known
}

/// Merge bits known from context-dependent facts into `known`.
///
/// Ports `llvm::computeKnownBitsFromContext`. Three sources feed it, each
/// attached to the query separately: an injected condition
/// ([`ValueTrackingQuery::with_condition_context`]), the dominating branch
/// conditions ([`ValueTrackingQuery::with_dominating_conditions`], which also
/// needs a dominator tree), and the `@llvm.assume` calls
/// ([`ValueTrackingQuery::with_assumptions`], which also needs a context
/// instruction). A query carrying none of them returns `known` unchanged.
///
/// Conflicting facts mean the path is unreachable; upstream resets to unknown
/// rather than propagating a contradiction, and so does this.
///
/// One arm is not ported: the operand-bundle alignment refinement, which needs
/// `getKnowledgeFromBundle` (`llvm/Analysis/AssumeBundleQueries.h`) — see the
/// [`assumptions`](crate::analysis::assumption_cache) module header. Its absence only leaves
/// bits unknown.
pub fn compute_known_bits_from_context<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    known: KnownBits,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> KnownBits {
    known_bits_from_context(value, known, query, 0)
}

/// Ports `computeKnownBitsFromContext` at an explicit recursion depth.
fn known_bits_from_context<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    known: KnownBits,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> KnownBits {
    // The query keeps its context at `ReadOnly`, and every fact below pairs
    // `value` with it; the answer carries no handle, so reading `value` at the
    // context's capability changes nothing a caller sees.
    let value = value.read_only();
    let mut known = known;

    // Handle the injected condition.
    if let Some(context) = query.condition_context()
        && context.affects(value)
    {
        known = known_bits_from_cond(
            value,
            context.condition(),
            known,
            query,
            context.is_inverted(),
            depth,
        );
    }

    let Some(context_instruction) = query.context_instruction() else {
        return known;
    };

    // Handle dominating conditions.
    if let (Some(cache), Some(tree)) = (query.dominating_conditions(), query.dominator_tree()) {
        known = fold_dominating_conditions(
            value,
            context_instruction,
            cache,
            tree,
            known,
            |known, condition, is_true| {
                known_bits_from_cond(value, condition, known, query, !is_true, depth)
            },
        );

        if known.has_conflict() {
            known = KnownBits::unknown(known.bit_width());
        }
    }

    let Some(cache) = query.assumptions() else {
        return known;
    };
    let Ok(context_view) = InstructionView::try_from(context_instruction) else {
        return known;
    };
    let bit_width = known.bit_width();
    let valid_here = |assume: &InstructionView<'ctx, B, ReadOnly>| {
        is_valid_assume_for_context(assume, &context_view, query.dominator_tree(), false)
    };

    // Note: the patterns below must be kept in sync with
    // `find_values_affected_by_condition`, which is what filled the cache.
    for assumption in cache.assumptions_for(value) {
        // The operand-bundle half needs `getKnowledgeFromBundle`, which is not
        // ported; the index is still recorded, so the arm can be filled in
        // without re-scanning.
        if assumption.source() != AssumptionSource::Condition {
            continue;
        }
        let Some(assume) = assumption.assume(module_ref(value)) else {
            continue;
        };
        let Some(argument) = assume_argument(assume.to_erased()) else {
            continue;
        };

        // Upstream asserts the operand is `i1` in the first three arms.
        if argument == value && valid_here(&assume) {
            known.set_all_ones();
            return known;
        }
        if not_operand(argument) == Some(value) && valid_here(&assume) {
            known.set_all_zero();
            return known;
        }
        if let Some((source, no_unsigned_wrap)) = trunc_source_and_no_unsigned_wrap(argument)
            && source == value
            && valid_here(&assume)
        {
            if no_unsigned_wrap {
                return KnownBits::make_constant(ApInt::one_bit_set(bit_width, 0));
            }
            known.set_known_one_bit(0);
            return known;
        }

        // The remaining tests are all recursive, so bail out at the limit.
        if depth == query.max_depth() {
            continue;
        }
        if !matches!(
            instruction_kind(argument),
            Some(InstructionKindData::Icmp(_))
        ) {
            continue;
        }
        if !valid_here(&assume) {
            continue;
        }
        known = known_bits_from_int_compare_cond(value, argument, known, query, false);
    }

    // A conflicting assumption means undefined behaviour on this path.
    if known.has_conflict() {
        known = KnownBits::unknown(known.bit_width());
    }
    known
}

/// Adjust `known` for the select arm `arm` with what `condition` implies.
///
/// Ports `llvm::adjustKnownBitsForSelectArm`. `invert` picks the false arm.
///
/// Upstream's comment on the conflict case is inherited: `(x | 64) < 32 ? (x |
/// 64) : y` contradicts itself at bit 6, and the select is about to be
/// simplified away, so the original `known` comes back rather than a
/// contradiction.
pub fn adjust_known_bits_for_select_arm<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    known: KnownBits,
    condition: Value<'ctx, B, C>,
    arm: Value<'ctx, B, C>,
    invert: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<KnownBits> {
    // A constant arm is already as good as it gets.
    if known.is_constant() {
        return Ok(known);
    }

    // See what the condition implies about the bits of the arm.
    let from_condition = known_bits_from_cond(
        arm,
        condition,
        KnownBits::unknown(known.bit_width()),
        query,
        invert,
        1,
    );
    if from_condition.is_unknown() {
        return Ok(known);
    }

    let merged = from_condition.union_with(&known);
    if merged.has_conflict() {
        return Ok(known);
    }

    // Make sure what was found is valid. Relatively expensive, so left last.
    if !is_known_not_undef(arm, query)? {
        return Ok(known);
    }
    Ok(merged)
}

/// Ports `computeKnownBitsFromCond`.
fn known_bits_from_cond<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    condition: Value<'ctx, B, C>,
    known: KnownBits,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    invert: bool,
    depth: u32,
) -> KnownBits {
    let mut known = known;
    let bit_width = known.bit_width();

    if depth < query.max_depth()
        && let Some(LogicalOperation {
            lhs: a,
            rhs: b,
            operator,
        }) = logical_op_parts(condition)
    {
        let from_a = known_bits_from_cond(
            value,
            a,
            KnownBits::unknown(bit_width),
            query,
            invert,
            depth + 1,
        );
        let from_b = known_bits_from_cond(
            value,
            b,
            KnownBits::unknown(bit_width),
            query,
            invert,
            depth + 1,
        );
        // An assumed `and`, or an inverted `or`, gives both legs; the other way
        // round, only what the two legs agree on.
        let combined = if invert == (operator == LogicalOperator::And) {
            from_a.intersect_with(&from_b)
        } else {
            from_a.union_with(&from_b)
        };
        return known.union_with(&combined);
    }

    if matches!(
        instruction_kind(condition),
        Some(InstructionKindData::Icmp(_))
    ) {
        return known_bits_from_int_compare_cond(value, condition, known, query, invert);
    }

    if let Some((source, no_unsigned_wrap)) = trunc_source_and_no_unsigned_wrap(condition)
        && source == value
    {
        let mut destination = KnownBits::unknown(1);
        if invert {
            destination.set_all_zero();
        } else {
            destination.set_all_ones();
        }
        let extended = if no_unsigned_wrap {
            destination.zext(bit_width)
        } else {
            destination.anyext(bit_width)
        };
        return known.union_with(&extended);
    }

    if depth < query.max_depth()
        && let Some(inner) = not_operand(condition)
    {
        known = known_bits_from_cond(value, inner, known, query, !invert, depth + 1);
    }
    known
}

/// Ports `computeKnownBitsFromICmpCond`.
fn known_bits_from_int_compare_cond<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    compare: Value<'ctx, B, C>,
    known: KnownBits,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    invert: bool,
) -> KnownBits {
    let Some(InstructionKindData::Icmp(data)) = instruction_kind(compare) else {
        return known;
    };
    let predicate = if invert {
        data.predicate.inverse()
    } else {
        data.predicate
    };
    let lhs = value_from_slot(compare, data.lhs.get());
    let rhs = value_from_slot(compare, data.rhs.get());

    // Handle `icmp pred (trunc V), C`.
    if let Some((source, no_unsigned_wrap)) = trunc_source_and_no_unsigned_wrap(lhs)
        && source == value
    {
        let destination_width = value_bit_width(lhs, query.data_layout()).unwrap_or(0);
        let destination = known_bits_from_compare(
            lhs,
            predicate,
            lhs,
            rhs,
            KnownBits::unknown(destination_width),
            query,
        );
        let extended = if no_unsigned_wrap {
            destination.zext(known.bit_width())
        } else {
            destination.anyext(known.bit_width())
        };
        return known.union_with(&extended);
    }

    known_bits_from_compare(value, predicate, lhs, rhs, known, query)
}

/// Ports `computeKnownBitsFromCmp`.
fn known_bits_from_compare<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    predicate: IntPredicate,
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    known: KnownBits,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> KnownBits {
    let mut known = known;

    // A pointer compared against null is not covered by the integer logic
    // below, so upstream gives it its own arm and returns.
    if matches!(rhs.ty().kind(), TypeKind::Pointer { .. }) {
        if lhs == value && null_pointer_address_space(rhs).is_some() {
            match predicate {
                IntPredicate::Eq => known.set_all_zero(),
                IntPredicate::Sge | IntPredicate::Sgt => known.make_non_negative(),
                IntPredicate::Slt => known.make_negative(),
                _ => {}
            }
        }
        return known;
    }

    let bit_width = known.bit_width();
    // Upstream's `m_V` is `m_CombineOr(m_Specific(V), m_PtrToIntSameSize(DL, m_Specific(V)))`.
    let is_v = |candidate: Value<'ctx, B, C>| -> bool {
        candidate == value || ptr_to_int_same_size(candidate, query) == Some(value)
    };
    let Some(constant) = argument_constant(Some(rhs)) else {
        return known;
    };

    match predicate {
        IntPredicate::Eq => {
            if is_v(lhs) {
                // assume(V = C)
                known = known.union_with(&KnownBits::make_constant(constant));
            } else if let Some(other) = commutative_operand_beside(lhs, BitwiseOp::And, &is_v) {
                // assume(V & Mask = C): one bits in Mask carry C's bits to V.
                known.add_known_one_bits(&constant);
                if let Some(mask) = argument_constant(Some(other)) {
                    known.add_known_zero_bits(&(!constant).bitand(&mask));
                }
            } else if let Some(other) = commutative_operand_beside(lhs, BitwiseOp::Or, &is_v) {
                // assume(V | Mask = C): zero bits in Mask carry C's bits to V.
                known.add_known_zero_bits(&!constant.clone());
                if let Some(mask) = argument_constant(Some(other)) {
                    known.add_known_one_bits(&constant.bitand(&!mask));
                }
            } else if let Some(amount) = shift_of_by_constant(lhs, &is_v, ShiftDirection::Left)
                && amount < bit_width
            {
                // assume(V << ShAmt = C): C's known bits move right by ShAmt.
                let mut shifted = KnownBits::make_constant(constant);
                shifted >>= amount;
                known = known.union_with(&shifted);
            } else if let Some(amount) = shift_of_by_constant(lhs, &is_v, ShiftDirection::Right)
                && amount < bit_width
            {
                // assume(V >> ShAmt = C): C's known bits move left by ShAmt.
                let mut shifted = KnownBits::make_constant(constant);
                shifted <<= amount;
                known = known.union_with(&shifted);
            }
        }
        IntPredicate::Ne => {
            // assume(V & B != 0) where B is a power of two. Upstream writes
            // `m_And`, not `m_c_And`, so V must be the left operand.
            if constant.is_zero()
                && let Some(InstructionKindData::And(data)) = instruction_kind(lhs)
                && is_v(value_from_slot(lhs, data.lhs.get()))
                && let Some(mask) = argument_constant(Some(value_from_slot(lhs, data.rhs.get())))
                && mask.is_power_of_2()
            {
                known.add_known_one_bits(&mask);
            }
        }
        _ => {
            let offset = add_like_offset_beside(lhs, &is_v);
            if is_v(lhs) || offset.is_some() {
                let mut range = ConstantRange::make_allowed_icmp_region(
                    predicate,
                    &ConstantRange::single(constant.clone()),
                );
                if let Some(offset) = &offset {
                    range = range.sub(&ConstantRange::single(offset.clone()));
                }
                known = known.union_with(&range.to_known_bits());
            }
            if matches!(predicate, IntPredicate::Ugt | IntPredicate::Uge) {
                // X & Y u> C -> X u> C && Y u> C; X nuw- Y u> C -> X u> C.
                if commutative_operand_beside(lhs, BitwiseOp::And, &is_v).is_some()
                    || no_wrap_sub_beside(lhs, &is_v, WrapKind::NoUnsignedWrap)
                {
                    let bumped = if predicate == IntPredicate::Ugt {
                        constant.wrapping_add(&ApInt::one_bit_set(bit_width, 0))
                    } else {
                        constant.clone()
                    };
                    known.mark_high_bits_one(bumped.count_leading_ones());
                }
            }
            if matches!(predicate, IntPredicate::Ult | IntPredicate::Ule) {
                // X | Y u< C -> X u< C && Y u< C; X nuw+ Y u< C likewise.
                if commutative_operand_beside(lhs, BitwiseOp::Or, &is_v).is_some()
                    || no_wrap_add_beside(lhs, &is_v)
                {
                    let lowered = if predicate == IntPredicate::Ult {
                        constant.wrapping_sub(&ApInt::one_bit_set(bit_width, 0))
                    } else {
                        constant.clone()
                    };
                    known.mark_high_bits_zero(lowered.count_leading_zeros());
                }
            }
        }
    }
    known
}

/// Which bitwise operator [`commutative_operand_beside`] is looking for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BitwiseOp {
    And,
    Or,
}

/// Which direction [`shift_of_by_constant`] is looking for. `Right` covers both
/// `lshr` and `ashr`, matching upstream's `m_Shr`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ShiftDirection {
    Left,
    Right,
}

/// Which no-wrap flag a matcher requires.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WrapKind {
    NoUnsignedWrap,
}

/// The other operand when `value` is `and`/`or` with one operand accepted by
/// `is_wanted`. Ports `m_c_And(m_V, m_Value(Y))` and its `or` twin.
fn commutative_operand_beside<'ctx, B, C, F>(
    value: Value<'ctx, B, C>,
    op: BitwiseOp,
    is_wanted: &F,
) -> Option<Value<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    F: Fn(Value<'ctx, B, C>) -> bool,
{
    let data = match (instruction_kind(value)?, op) {
        (InstructionKindData::And(data), BitwiseOp::And) => data,
        (InstructionKindData::Or(data), BitwiseOp::Or) => data,
        _ => return None,
    };
    let lhs = value_from_slot(value, data.lhs.get());
    let rhs = value_from_slot(value, data.rhs.get());
    if is_wanted(lhs) {
        return Some(rhs);
    }
    is_wanted(rhs).then_some(lhs)
}

/// The shift amount when `value` shifts an operand accepted by `is_wanted` by a
/// constant. Ports `m_Shl(m_V, m_ConstantInt(ShAmt))` and `m_Shr`.
fn shift_of_by_constant<'ctx, B, C, F>(
    value: Value<'ctx, B, C>,
    is_wanted: &F,
    direction: ShiftDirection,
) -> Option<u32>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    F: Fn(Value<'ctx, B, C>) -> bool,
{
    let data = match (instruction_kind(value)?, direction) {
        (InstructionKindData::Shl(data), ShiftDirection::Left) => data,
        (
            InstructionKindData::Lshr(data) | InstructionKindData::Ashr(data),
            ShiftDirection::Right,
        ) => data,
        _ => return None,
    };
    if !is_wanted(value_from_slot(value, data.lhs.get())) {
        return None;
    }
    let amount = argument_constant(Some(value_from_slot(value, data.rhs.get())))?;
    // Upstream's `m_ConstantInt(ShAmt)` binds a `uint64_t`; the callers compare
    // it against the bit width, so saturating at `u32::MAX` cannot flip an arm.
    u32::try_from(amount.limited_value(u64::from(u32::MAX))).ok()
}

/// The constant offset when `value` is `add`/`or disjoint` of an operand
/// accepted by `is_wanted` and a constant. Ports
/// `m_AddLike(m_V, m_APInt(Offset))`.
fn add_like_offset_beside<'ctx, B, C, F>(value: Value<'ctx, B, C>, is_wanted: &F) -> Option<ApInt>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    F: Fn(Value<'ctx, B, C>) -> bool,
{
    let data = match instruction_kind(value)? {
        InstructionKindData::Add(data) => data,
        InstructionKindData::Or(data) if data.disjoint => data,
        _ => return None,
    };
    is_wanted(value_from_slot(value, data.lhs.get()))
        .then(|| argument_constant(Some(value_from_slot(value, data.rhs.get()))))?
}

/// Whether `value` is `sub nuw` with an operand accepted by `is_wanted` on the
/// left. Ports `m_NUWSub(m_V, m_Value())`.
fn no_wrap_sub_beside<'ctx, B, C, F>(
    value: Value<'ctx, B, C>,
    is_wanted: &F,
    wrap: WrapKind,
) -> bool
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    F: Fn(Value<'ctx, B, C>) -> bool,
{
    let Some(InstructionKindData::Sub(data)) = instruction_kind(value) else {
        return false;
    };
    let flagged = match wrap {
        WrapKind::NoUnsignedWrap => data.no_unsigned_wrap,
    };
    flagged && is_wanted(value_from_slot(value, data.lhs.get()))
}

/// Whether `value` is `add nuw` with an operand accepted by `is_wanted` on
/// either side. Ports `m_c_NUWAdd(m_V, m_Value())`.
fn no_wrap_add_beside<'ctx, B, C, F>(value: Value<'ctx, B, C>, is_wanted: &F) -> bool
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    F: Fn(Value<'ctx, B, C>) -> bool,
{
    let Some(InstructionKindData::Add(data)) = instruction_kind(value) else {
        return false;
    };
    data.no_unsigned_wrap
        && (is_wanted(value_from_slot(value, data.lhs.get()))
            || is_wanted(value_from_slot(value, data.rhs.get())))
}

/// The two operands of a logical `and`/`or`, and which of the two it is.
///
/// Ports `m_LogicalOp`: the bitwise spelling on an `i1`, or the poison-blocking
/// `select` spelling — `L ? R : false` for `and`, `L ? true : R` for `or`.
pub(crate) fn logical_op_parts<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<LogicalOperation<'ctx, B, C>> {
    if !matches!(scalar_type_kind(value), TypeKind::Integer { bits: 1 }) {
        return None;
    }
    match instruction_kind(value)? {
        InstructionKindData::And(data) => Some(LogicalOperation {
            lhs: value_from_slot(value, data.lhs.get()),
            rhs: value_from_slot(value, data.rhs.get()),
            operator: LogicalOperator::And,
        }),
        InstructionKindData::Or(data) => Some(LogicalOperation {
            lhs: value_from_slot(value, data.lhs.get()),
            rhs: value_from_slot(value, data.rhs.get()),
            operator: LogicalOperator::Or,
        }),
        InstructionKindData::Select(data) => {
            let condition = value_from_slot(value, data.cond.get());
            // Don't match a scalar select of bool vectors.
            if condition.ty().slot_trusting_same_module() != value.ty().slot_trusting_same_module()
            {
                return None;
            }
            let true_value = value_from_slot(value, data.true_val.get());
            let false_value = value_from_slot(value, data.false_val.get());
            if argument_constant(Some(false_value)).is_some_and(|c| c.is_zero()) {
                return Some(LogicalOperation {
                    lhs: condition,
                    rhs: true_value,
                    operator: LogicalOperator::And,
                });
            }
            argument_constant(Some(true_value))
                .is_some_and(|c| c.is_all_ones())
                .then_some(LogicalOperation {
                    lhs: condition,
                    rhs: false_value,
                    operator: LogicalOperator::Or,
                })
        }
        _ => None,
    }
}

/// A logical `and` / `or` [`logical_op_parts`] matched: its two operands and
/// which operator it is — `m_LogicalOp`'s captures plus the
/// `m_LogicalAnd` / `m_LogicalOr` split upstream's callers branch on.
pub(crate) struct LogicalOperation<'ctx, B: ModuleBrand, C: Capability> {
    pub(crate) lhs: Value<'ctx, B, C>,
    pub(crate) rhs: Value<'ctx, B, C>,
    pub(crate) operator: LogicalOperator,
}

/// Which logical operator a [`LogicalOperation`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogicalOperator {
    /// `and`, or `select L, R, false`.
    And,
    /// `or`, or `select L, true, R`.
    Or,
}

/// The source of a `trunc` and whether it carries `nuw`. Ports the
/// `dyn_cast<TruncInst>` / `hasNoUnsignedWrap` pair.
fn trunc_source_and_no_unsigned_wrap<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<(Value<'ctx, B, C>, bool)> {
    let InstructionKindData::Cast(data) = instruction_kind(value)? else {
        return None;
    };
    (data.kind == CastOpcode::Trunc).then(|| (value_from_slot(value, data.src.get()), data.nuw))
}

/// The condition operand of an `@llvm.assume`.
pub(crate) fn assume_argument<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    assume: Value<'ctx, B, C>,
) -> Option<Value<'ctx, B, C>> {
    let InstructionKindData::Call(data) = instruction_kind(assume)? else {
        return None;
    };
    Some(value_from_slot(assume, data.args.first()?.get()))
}

/// The kind of the value's scalar type, peeling one vector layer.
fn scalar_type_kind<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> TypeKind {
    let ty = value.ty();
    match ty.data().as_vector() {
        Some((element, _, _)) => Type::new(element, ty.module).kind(),
        None => ty.kind(),
    }
}

// --------------------------------------------------------------------------
// Undef / poison reasoning
// --------------------------------------------------------------------------

/// Which of undef and poison a query is asking about. Ports upstream's
/// `UndefPoisonKind` (`ValueTracking.cpp`).
///
/// Upstream spells this as a bitmask (`PoisonOnly = 1 << 0`,
/// `UndefOnly = 1 << 1`, `UndefOrPoison = PoisonOnly | UndefOnly`) and reads it
/// back through `includesPoison` / `includesUndef`. Only three of the four bit
/// patterns are ever constructed, so llvmkit spells the same thing as a
/// three-variant enum and the two readers as methods — the empty mask is
/// unrepresentable rather than merely unused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UndefPoisonKind {
    PoisonOnly,
    UndefOnly,
    UndefOrPoison,
}

impl UndefPoisonKind {
    /// Ports `includesPoison`.
    fn includes_poison(self) -> bool {
        matches!(self, Self::PoisonOnly | Self::UndefOrPoison)
    }

    /// Ports `includesUndef`.
    fn includes_undef(self) -> bool {
        matches!(self, Self::UndefOnly | Self::UndefOrPoison)
    }
}

/// Return true when the operator can *create* poison that its operands did not
/// carry. Ports `llvm::canCreatePoison`.
///
/// `consider_flags_and_metadata` mirrors upstream's parameter: with it set, an
/// operator carrying a poison-generating annotation answers true on that basis
/// alone. The annotations are `Operator::hasPoisonGeneratingAnnotations`'s:
/// the flags (`nuw` and `nsw` of `add`, `sub`, `mul`, `shl` and `trunc`;
/// `exact`; `disjoint`; a `getelementptr`'s no-wrap flags and `inrange`;
/// `nneg` of `zext` and `uitofp`; `samesign`; and `nnan` or `ninf` of an
/// `FPMathOperator`), and of an instruction its `range`, `align` or `nonnull`
/// return attribute and its `!range`, `!nonnull` or `!align` metadata.
pub fn can_create_poison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    consider_flags_and_metadata: bool,
) -> bool {
    can_create_undef_or_poison_kind(
        value,
        UndefPoisonKind::PoisonOnly,
        consider_flags_and_metadata,
    )
}

/// Return true when the operator can create undef *or* poison. Ports
/// `llvm::canCreateUndefOrPoison`.
pub fn can_create_undef_or_poison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    consider_flags_and_metadata: bool,
) -> bool {
    can_create_undef_or_poison_kind(
        value,
        UndefPoisonKind::UndefOrPoison,
        consider_flags_and_metadata,
    )
}

/// What `dyn_cast<Operator>(V)` admits: an instruction, or a constant
/// expression.
///
/// llvmkit stores a constant expression in five shapes, the five that
/// [`Constant::kind`] classifies as [`ConstantKind::Expr`]. One keeps its
/// operands; the four compact ones stand for the expression each prints as,
/// and are read as that expression.
#[derive(Clone, Copy)]
enum OperatorRef<'ctx> {
    /// An instruction: its payload, and beside it the metadata
    /// `Instruction::hasPoisonGeneratingMetadata` reads.
    Instruction(&'ctx InstructionData),
    /// A constant expression stored with its operands.
    Expression(&'ctx ConstantExprData),
    /// [`ConstantData::GepOffset`] at a nonzero offset, which prints as
    /// `getelementptr inbounds (i8, ptr @base, i64 off)`. At a zero offset it
    /// is the base global itself, and no operator.
    GlobalOffset { base: ValueSlot },
    /// [`ConstantData::SymbolDelta`], or [`ConstantData::SymbolDeltaPlus`]
    /// with a zero addend: `sub (i64 ptrtoint (ptr @hi to i64), i64 ptrtoint
    /// (ptr @lo to i64))`.
    SymbolDelta { hi: ValueSlot, lo: ValueSlot },
    /// [`ConstantData::SymbolDeltaPlus`] with a nonzero addend: `add (i64
    /// <the symbol difference>, i64 addend)`.
    SymbolDeltaPlus { hi: ValueSlot, lo: ValueSlot },
    /// A scalable splat: the `shufflevector (insert, poison,
    /// zeroinitializer)` `ConstantVector::getSplat` builds, whose `insert`,
    /// `insertelement (poison, V, i64 0)`, the splat stores.
    ScalableSplat { insert: ValueSlot },
}

/// Ports `dyn_cast<Operator>(V)`, read off llvmkit's storage.
fn operator_ref<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<OperatorRef<'ctx>> {
    let constant = match &value.data().kind {
        ValueKindData::Instruction(instruction) => {
            return Some(OperatorRef::Instruction(instruction));
        }
        ValueKindData::Constant(constant) => constant,
        _ => return None,
    };
    // Matched exhaustively, as `Constant::kind` is: a new constant kind has to
    // be classified as an operator or not.
    match constant {
        ConstantData::Expr(expression) => Some(OperatorRef::Expression(expression)),
        ConstantData::GepOffset { off: 0, .. } => None,
        ConstantData::GepOffset { base_id, .. } => {
            Some(OperatorRef::GlobalOffset { base: *base_id })
        }
        ConstantData::SymbolDelta { hi_id, lo_id }
        | ConstantData::SymbolDeltaPlus {
            hi_id,
            lo_id,
            addend: 0,
        } => Some(OperatorRef::SymbolDelta {
            hi: *hi_id,
            lo: *lo_id,
        }),
        ConstantData::SymbolDeltaPlus { hi_id, lo_id, .. } => Some(OperatorRef::SymbolDeltaPlus {
            hi: *hi_id,
            lo: *lo_id,
        }),
        // A scalable splat is upstream's `shufflevector` expression. A fixed
        // one is a `ConstantDataVector` or a `ConstantVector`, no `Operator`.
        ConstantData::Splat {
            insert: Some(insert),
            ..
        } => Some(OperatorRef::ScalableSplat { insert: *insert }),
        ConstantData::Splat { .. }
        | ConstantData::Aggregate(_)
        | ConstantData::Int(_)
        | ConstantData::Float(_)
        | ConstantData::GlobalValueRef { .. }
        | ConstantData::PointerNull
        | ConstantData::ForwardRefPlaceholder
        | ConstantData::AggregateZero
        | ConstantData::BlockAddress { .. }
        | ConstantData::DsoLocalEquivalent { .. }
        | ConstantData::NoCfi { .. }
        | ConstantData::TokenNone
        | ConstantData::TargetExtNone
        | ConstantData::PtrAuth { .. }
        | ConstantData::Undef
        | ConstantData::Poison => None,
    }
}

/// Ports the static `canCreateUndefOrPoison(Op, Kind, ConsiderFlagsAndMetadata)`.
///
/// Upstream takes an `Operator`. A value that is none answers `false`, as an
/// operator that creates nothing does; the public entries take any value, and
/// every caller in this file asks only of an operator. Upstream's one `switch`
/// over the opcode is split by storage: [`instruction_can_create_undef_or_poison`]
/// holds an instruction's arms and [`expression_can_create_undef_or_poison`] a
/// stored expression's, each in the switch's order, and a compact expression
/// answers here as the expression it prints as.
fn can_create_undef_or_poison_kind<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    kind: UndefPoisonKind,
    consider_flags_and_metadata: bool,
) -> bool {
    let Some(operator) = operator_ref(value) else {
        return false;
    };

    if consider_flags_and_metadata
        && kind.includes_poison()
        && has_poison_generating_annotations(value, operator)
    {
        return true;
    }

    match operator {
        OperatorRef::Instruction(instruction) => {
            instruction_can_create_undef_or_poison(value, &instruction.kind, kind)
        }
        OperatorRef::Expression(expression) => {
            expression_can_create_undef_or_poison(value, expression, kind)
        }
        // `case Instruction::GetElementPtr: return false;`
        OperatorRef::GlobalOffset { .. } => false,
        // A `sub` and an `add` reach `default`, where
        // `Instruction::isBinaryOp(Opcode)` answers `false`.
        OperatorRef::SymbolDelta { .. } | OperatorRef::SymbolDeltaPlus { .. } => false,
        // `case Instruction::ShuffleVector:` over the splat's mask, which is
        // all zeros, so `is_contained(Mask, PoisonMaskElem)` is false.
        OperatorRef::ScalableSplat { .. } => false,
    }
}

/// The `canCreateUndefOrPoison` switch over an instruction's opcode, its arms
/// in the switch's order. The annotations test before the switch is
/// [`can_create_undef_or_poison_kind`]'s.
fn instruction_can_create_undef_or_poison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    instruction: &InstructionKindData,
    kind: UndefPoisonKind,
) -> bool {
    match instruction {
        // `case Instruction::Shl: case Instruction::AShr: case
        // Instruction::LShr: return includesPoison(Kind) &&
        // !shiftAmountKnownInRange(Op->getOperand(1));`
        InstructionKindData::Shl(data)
        | InstructionKindData::Ashr(data)
        | InstructionKindData::Lshr(data) => {
            kind.includes_poison()
                && !shift_amount_known_in_range(value_from_slot(value, data.rhs.get()))
        }

        // `case Instruction::FPToSI: case Instruction::FPToUI:` — "fptosi/ui
        // yields poison if the resulting value does not fit in the destination
        // type." `return true;`
        InstructionKindData::Cast(data)
            if matches!(data.kind, CastOpcode::FpToSi | CastOpcode::FpToUi) =>
        {
            true
        }

        // `case Instruction::Call:` — the intrinsic `switch`, then
        // `[[fallthrough]];` into the `CallBase` arm below it.
        InstructionKindData::Call(data) => {
            if intrinsic_cannot_create_undef_or_poison(value, data, kind) {
                return false;
            }
            call_base_can_create_undef_or_poison(value, instruction)
        }
        // `case Instruction::CallBr: case Instruction::Invoke:`
        InstructionKindData::CallBr(_) | InstructionKindData::Invoke(_) => {
            call_base_can_create_undef_or_poison(value, instruction)
        }

        // `case Instruction::InsertElement: case Instruction::ExtractElement:`
        // — "If index exceeds the length of the vector, it returns poison";
        // the index is operand 2 of an `insertelement`, 1 of an
        // `extractelement`.
        InstructionKindData::InsertElement(data) => {
            kind.includes_poison()
                && !lane_index_known_in_range(
                    Some(value_from_slot(value, data.vector.get())),
                    Some(value_from_slot(value, data.index.get())),
                )
        }
        InstructionKindData::ExtractElement(data) => {
            kind.includes_poison()
                && !lane_index_known_in_range(
                    Some(value_from_slot(value, data.vector.get())),
                    Some(value_from_slot(value, data.index.get())),
                )
        }

        // `case Instruction::ShuffleVector: return includesPoison(Kind) &&
        // is_contained(Mask, PoisonMaskElem);`
        InstructionKindData::ShuffleVector(data) => {
            kind.includes_poison() && data.mask.contains(&ShuffleMaskElem::Poison)
        }

        // `case Instruction::FNeg:` … `case Instruction::GetElementPtr:
        // return false;`
        InstructionKindData::Fneg(_)
        | InstructionKindData::Phi(_)
        | InstructionKindData::Select(_)
        | InstructionKindData::ExtractValue(_)
        | InstructionKindData::InsertValue(_)
        | InstructionKindData::Freeze(_)
        | InstructionKindData::Icmp(_)
        | InstructionKindData::Fcmp(_)
        | InstructionKindData::Gep(_) => false,

        // `case Instruction::AddrSpaceCast: return true;`
        InstructionKindData::Cast(data) if data.kind == CastOpcode::AddrSpaceCast => true,

        // `default:` — `if (isa<CastInst>(Op) || (CE && CE->isCast())) return
        // false;`
        InstructionKindData::Cast(_) => false,
        // `else if (Instruction::isBinaryOp(Opcode)) return false;` — "Be
        // conservative and return true."
        other => !is_binary_operator_kind(other),
    }
}

/// `case Instruction::Call:`'s `if (auto *II = dyn_cast<IntrinsicInst>(Op))
/// switch (II->getIntrinsicID())`: whether one of its cases returns `false`.
/// A case that `break`s, an intrinsic with no case, and a call that is no
/// intrinsic call fall through to the `CallBase` arm, which this answers
/// `false` for.
///
/// `IntrinsicInst::classof` asks that the called operand be a `Function` and
/// `isIntrinsic()`, and `getIntrinsicID()` is that function's `IntID`
/// ([`FunctionValue::intrinsic_id`]).
///
/// The `ctlz` / `cttz` / `abs` case reads `cast<ConstantInt>(
/// II->getArgOperand(1))`, which asserts that the operand is a `ConstantInt`
/// (the verifier requires an `immarg`). llvmkit takes no runtime panic: an
/// operand that is none, or a call with no such operand, is read as no null
/// value, so the case `break`s and the `CallBase` arm answers. That is the
/// answer that claims less.
fn intrinsic_cannot_create_undef_or_poison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    call: &CallInstData,
    kind: UndefPoisonKind,
) -> bool {
    let Ok(function) =
        FunctionValue::<Dyn, B, C>::try_from(value_from_slot(anchor, call.callee.get()))
    else {
        return false;
    };
    if !function.is_intrinsic() {
        return false;
    }
    let argument = |index: usize| {
        call.args
            .get(index)
            .map(|slot| value_from_slot(anchor, slot.get()))
    };
    match function.intrinsic_id() {
        // "TODO: Add more intrinsics." `case Intrinsic::ctlz: case
        // Intrinsic::cttz: case Intrinsic::abs: if
        // (cast<ConstantInt>(II->getArgOperand(1))->isNullValue()) return
        // false; break;`
        Some(IntrinsicId::CTLZ | IntrinsicId::CTTZ | IntrinsicId::ABS) => {
            argument_constant(argument(1)).is_some_and(|operand| operand.is_zero())
        }
        // `case Intrinsic::sshl_sat: case Intrinsic::ushl_sat: if
        // (!includesPoison(Kind) || shiftAmountKnownInRange(
        // II->getArgOperand(1))) return false; break;`
        Some(IntrinsicId::SSHL_SAT | IntrinsicId::USHL_SAT) => {
            !kind.includes_poison() || argument(1).is_some_and(shift_amount_known_in_range)
        }
        _ => false,
    }
}

/// `case Instruction::CallBr: case Instruction::Invoke:`, which the `Call`
/// arm falls through into:
///
/// ```text
/// const auto *CB = cast<CallBase>(Op);
/// return !CB->hasRetAttr(Attribute::NoUndef) &&
///        !CB->hasFnAttr(Attribute::NoCreateUndefOrPoison);
/// ```
///
/// Both read the called function's attributes as well as the call site's
/// ([`CallBaseParts::has_return_attribute`],
/// [`CallBaseParts::has_function_attribute`]). Every caller passes a `call`,
/// `invoke` or `callbr`, which `cast<CallBase>` asserts; anything else would
/// answer `true`, the default arm's "Be conservative" answer.
fn call_base_can_create_undef_or_poison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    instruction: &InstructionKindData,
) -> bool {
    CallBaseParts::of(anchor.module.context(), instruction).is_none_or(|call| {
        !call.has_return_attribute(anchor.module, AttrKind::NoUndef)
            && !call.has_function_attribute(anchor.module, AttrKind::NoCreateUndefOrPoison)
    })
}

/// The `canCreateUndefOrPoison` switch over a constant expression's opcode,
/// its arms in the switch's order. No llvmkit expression is a shift, an
/// `fptosi` or `fptoui`, or a call, so those arms are not reached, and neither
/// is `default`'s closing `return true`: every expression opcode left is a
/// cast or a binary operator.
fn expression_can_create_undef_or_poison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    expression: &ConstantExprData,
    kind: UndefPoisonKind,
) -> bool {
    match expression.opcode {
        // `case Instruction::InsertElement: case Instruction::ExtractElement:`
        // — the index is operand 2 of an `insertelement`, 1 of an
        // `extractelement`.
        ConstantExprOpcode::InsertElement | ConstantExprOpcode::ExtractElement => {
            let index_operand = if expression.opcode == ConstantExprOpcode::InsertElement {
                2
            } else {
                1
            };
            let operand = |position: usize| {
                expression
                    .operands
                    .get(position)
                    .map(|&slot| value_from_slot(anchor, slot))
            };
            kind.includes_poison() && !lane_index_known_in_range(operand(0), operand(index_operand))
        }
        // `case Instruction::ShuffleVector:` reads
        // `cast<ConstantExpr>(Op)->getShuffleMask()`. llvmkit keeps the mask as
        // the expression's third operand, a constant vector, and reads it as
        // `ShuffleVectorInst::getShuffleMask` reads one; a mask it cannot read
        // is taken to hold a poison lane, the answer that claims nothing.
        ConstantExprOpcode::ShuffleVector => {
            kind.includes_poison() && expression_shuffle_mask_has_poison_lane(anchor, expression)
        }
        // `case Instruction::GetElementPtr: return false;`
        ConstantExprOpcode::GetElementPtr => false,
        // `case Instruction::AddrSpaceCast: return true;`
        ConstantExprOpcode::AddrSpaceCast => true,
        // `default:` — `CE && CE->isCast()`.
        ConstantExprOpcode::Trunc
        | ConstantExprOpcode::PtrToAddr
        | ConstantExprOpcode::PtrToInt
        | ConstantExprOpcode::IntToPtr
        | ConstantExprOpcode::BitCast => false,
        // `default:` — `Instruction::isBinaryOp(Opcode)`.
        ConstantExprOpcode::Add | ConstantExprOpcode::Sub | ConstantExprOpcode::Xor => false,
    }
}

/// Whether the mask of a `shufflevector` expression, its third operand read as
/// `ShuffleVectorInst::getShuffleMask` reads a mask constant, has a
/// `PoisonMaskElem` lane (an `undef` or `poison` lane). A mask it cannot read
/// is taken to have one, the answer that claims nothing. A mask stored in one
/// slot answers from that slot (`Constant::has_uniform_lanes`), so a long `splat`
/// mask is not decoded lane by lane (`docs/divergences.md` D40).
fn expression_shuffle_mask_has_poison_lane<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    expression: &ConstantExprData,
) -> bool {
    let Some(mask) = expression
        .operands
        .get(2)
        .and_then(|&mask| Constant::try_from(value_from_slot(anchor, mask)).ok())
    else {
        return true;
    };
    // A zero mask, fixed or scalable, is every lane `0`; an `undef` or
    // `poison` mask every lane `PoisonMaskElem`.
    if mask.is_null_value() {
        return false;
    }
    if matches!(mask.kind(), ConstantKind::Data(ConstantDataKind::Undef(_))) {
        return true;
    }
    if mask.has_uniform_lanes()
        && let Some(lane) = mask.aggregate_element(0)
    {
        return matches!(lane.kind(), ConstantKind::Data(ConstantDataKind::Undef(_)));
    }
    shufflevector_mask_from_constant(mask)
        .is_none_or(|mask| mask.contains(&ShuffleMaskElem::Poison))
}

/// Ports `Operator::hasPoisonGeneratingAnnotations` (`Operator.cpp`):
///
/// ```text
/// if (hasPoisonGeneratingFlags())
///   return true;
/// auto *I = dyn_cast<Instruction>(this);
/// return I && (I->hasPoisonGeneratingReturnAttributes() ||
///              I->hasPoisonGeneratingMetadata());
/// ```
///
/// `anchor` is the operator's own value: an instruction's result type is what
/// `FPMathOperator::classof` reads, and its module what an attribute query
/// reads.
fn has_poison_generating_annotations<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    operator: OperatorRef<'ctx>,
) -> bool {
    if has_poison_generating_flags(anchor, operator) {
        return true;
    }
    match operator {
        OperatorRef::Instruction(instruction) => {
            instruction_has_poison_generating_return_attributes(anchor, &instruction.kind)
                || instruction_has_poison_generating_metadata(instruction)
        }
        // `dyn_cast<Instruction>` is null for a constant expression.
        OperatorRef::Expression(_)
        | OperatorRef::GlobalOffset { .. }
        | OperatorRef::SymbolDelta { .. }
        | OperatorRef::SymbolDeltaPlus { .. }
        | OperatorRef::ScalableSplat { .. } => false,
    }
}

/// Ports `Operator::hasPoisonGeneratingFlags` (`Operator.cpp`). Its one
/// `switch` over the opcode is split by storage:
/// [`instruction_has_poison_generating_flags`] holds an instruction's arms and
/// [`expression_has_poison_generating_flags`] a stored expression's, each in
/// the switch's order, and a compact expression has the flags of the
/// expression it prints as.
fn has_poison_generating_flags<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    operator: OperatorRef<'ctx>,
) -> bool {
    match operator {
        OperatorRef::Instruction(instruction) => {
            instruction_has_poison_generating_flags(anchor, &instruction.kind)
        }
        OperatorRef::Expression(expression) => expression_has_poison_generating_flags(expression),
        // `getelementptr inbounds`: `GEP->getNoWrapFlags() !=
        // GEPNoWrapFlags::none()`.
        OperatorRef::GlobalOffset { .. } => true,
        // A `sub` or an `add` with neither `nuw` nor `nsw`, and a
        // `shufflevector`, which reaches `default` and is no `FPMathOperator`.
        OperatorRef::SymbolDelta { .. }
        | OperatorRef::SymbolDeltaPlus { .. }
        | OperatorRef::ScalableSplat { .. } => false,
    }
}

/// `Operator::hasPoisonGeneratingFlags` of a constant expression, its arms in
/// the switch's order.
fn expression_has_poison_generating_flags(expression: &ConstantExprData) -> bool {
    match expression.opcode {
        // `case Instruction::Add: case Instruction::Sub:` (and `Mul` and
        // `Shl`, which no llvmkit expression is) —
        // `OBO->hasNoUnsignedWrap() || OBO->hasNoSignedWrap()`.
        ConstantExprOpcode::Add | ConstantExprOpcode::Sub => match &expression.flags {
            ConstantExprFlags::Overflowing(flags) => flags.nuw() || flags.nsw(),
            ConstantExprFlags::None | ConstantExprFlags::Gep(_) => false,
        },
        // `case Instruction::Trunc:` asks `dyn_cast<TruncInst>`, which no
        // expression is.
        ConstantExprOpcode::Trunc => false,
        // `case Instruction::GetElementPtr:` — `GEP->getNoWrapFlags() !=
        // GEPNoWrapFlags::none() || GEP->getInRange() != std::nullopt`.
        ConstantExprOpcode::GetElementPtr => match &expression.flags {
            ConstantExprFlags::Gep(flags) => {
                !flags.no_wrap().is_empty() || flags.in_range().is_some()
            }
            ConstantExprFlags::None | ConstantExprFlags::Overflowing(_) => false,
        },
        // `default:` asks `dyn_cast<FPMathOperator>`, whose `classof` admits
        // only an instruction.
        ConstantExprOpcode::Xor
        | ConstantExprOpcode::PtrToAddr
        | ConstantExprOpcode::PtrToInt
        | ConstantExprOpcode::IntToPtr
        | ConstantExprOpcode::BitCast
        | ConstantExprOpcode::AddrSpaceCast
        | ConstantExprOpcode::ShuffleVector
        | ConstantExprOpcode::InsertElement
        | ConstantExprOpcode::ExtractElement => false,
    }
}

/// `Operator::hasPoisonGeneratingFlags` of an instruction, its arms in the
/// switch's order. `anchor` is the instruction's own value, whose result type
/// the `default:` arm's `FPMathOperator::classof` reads.
fn instruction_has_poison_generating_flags<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    kind: &InstructionKindData,
) -> bool {
    match kind {
        // `case Instruction::Add: case Instruction::Sub: case Instruction::Mul:
        // case Instruction::Shl:` — `OBO->hasNoUnsignedWrap() ||
        // OBO->hasNoSignedWrap()`.
        InstructionKindData::Add(data)
        | InstructionKindData::Sub(data)
        | InstructionKindData::Mul(data)
        | InstructionKindData::Shl(data) => data.no_unsigned_wrap || data.no_signed_wrap,
        // `case Instruction::Trunc:` — `if (auto *TI = dyn_cast<TruncInst>(this))
        // return TI->hasNoUnsignedWrap() || TI->hasNoSignedWrap();`, which an
        // instruction always is.
        InstructionKindData::Cast(data) if data.kind == CastOpcode::Trunc => data.nuw || data.nsw,
        // `case Instruction::UDiv: case Instruction::SDiv: case
        // Instruction::AShr: case Instruction::LShr:` — `isExact()`.
        InstructionKindData::Udiv(data)
        | InstructionKindData::Sdiv(data)
        | InstructionKindData::Ashr(data)
        | InstructionKindData::Lshr(data) => data.is_exact,
        // `case Instruction::Or:` — `isDisjoint()`.
        InstructionKindData::Or(data) => data.disjoint,
        // `case Instruction::GetElementPtr:` — `GEP->getNoWrapFlags() !=
        // GEPNoWrapFlags::none() || GEP->getInRange() != std::nullopt`.
        // "inrange exists on constexpr only": `GEPOperator::getInRange` of an
        // instruction is `std::nullopt`.
        InstructionKindData::Gep(data) => !data.flags.is_empty(),
        // `case Instruction::UIToFP: case Instruction::ZExt:` — `if (auto *NNI =
        // dyn_cast<PossiblyNonNegInst>(this)) return NNI->hasNonNeg();`, which
        // an instruction of either opcode always is.
        InstructionKindData::Cast(data)
            if matches!(data.kind, CastOpcode::UiToFp | CastOpcode::Zext) =>
        {
            data.nneg()
        }
        // `case Instruction::ICmp:` — `cast<ICmpInst>(this)->hasSameSign()`.
        InstructionKindData::Icmp(data) => data.samesign,
        // `default:` — `if (const auto *FP = dyn_cast<FPMathOperator>(this))
        // return FP->hasNoNaNs() || FP->hasNoInfs(); return false;`
        _ => fp_math_operator_flags(anchor).is_some_and(|flags| {
            flags.contains(FastMathFlags::NO_NANS) || flags.contains(FastMathFlags::NO_INFS)
        }),
    }
}

/// Ports `Instruction::hasPoisonGeneratingReturnAttributes`
/// (`Instruction.cpp`):
///
/// ```text
/// if (const auto *CB = dyn_cast<CallBase>(this)) {
///   AttributeSet RetAttrs = CB->getAttributes().getRetAttrs();
///   return RetAttrs.hasAttribute(Attribute::Range) ||
///          RetAttrs.hasAttribute(Attribute::Alignment) ||
///          RetAttrs.hasAttribute(Attribute::NonNull);
/// }
/// return false;
/// ```
///
/// It reads the call site's own list only, and not the called function's, as
/// `CallBase::hasRetAttr` would.
fn instruction_has_poison_generating_return_attributes<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    anchor: Value<'ctx, B, C>,
    kind: &InstructionKindData,
) -> bool {
    let Some(call) = CallBaseParts::of(anchor.module.context(), kind) else {
        return false;
    };
    let return_attributes = call.attributes.return_attrs();
    [AttrKind::Range, AttrKind::Alignment, AttrKind::NonNull]
        .into_iter()
        .any(|kind| return_attributes.has_kind(AttrIndex::Return, kind))
}

/// Ports `Instruction::hasPoisonGeneratingMetadata` (`Instruction.cpp`):
/// `any_of(Metadata::PoisonGeneratingIDs, [this](unsigned ID) { return
/// hasMetadata(ID); })`, whose kinds are `MD_range`, `MD_nonnull` and
/// `MD_align`, in that order (`Metadata.h`).
fn instruction_has_poison_generating_metadata(instruction: &InstructionData) -> bool {
    let metadata = instruction.metadata();
    [
        MetadataAttachmentKind::Range,
        MetadataAttachmentKind::NonNull,
        MetadataAttachmentKind::Align,
    ]
    .iter()
    .any(|kind| metadata.get(kind).is_some())
}

/// Ports `shiftAmountKnownInRange` (`ValueTracking.cpp`): "Shifts return poison
/// if shiftwidth is larger than the bitwidth."
///
/// ```text
/// auto *C = dyn_cast<Constant>(ShiftAmount);
/// if (!C) return false;
/// if (auto *FVTy = dyn_cast<FixedVectorType>(C->getType())) {
///   for (unsigned i = 0; i < NumElts; ++i)
///     ShiftAmounts.push_back(C->getAggregateElement(i));
/// } else if (isa<ScalableVectorType>(C->getType()))
///   return false; // Can't tell, just return false to be safe
/// else
///   ShiftAmounts.push_back(C);
/// return all_of(ShiftAmounts, [](const Constant *C) {
///   auto *CI = dyn_cast_or_null<ConstantInt>(C);
///   return CI && CI->getValue().ult(C->getType()->getIntegerBitWidth());
/// });
/// ```
///
/// Upstream collects a fixed vector's lanes into a list before it tests them.
/// The test reads nothing but the lane, so here each lane is tested as it is
/// read, in the same order, and no list as long as the vector is ever built.
/// `all_of` stops at the first lane that fails, as `Iterator::all` does.
fn shift_amount_known_in_range<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    shift_amount: Value<'ctx, B, C>,
) -> bool {
    let Ok(constant) = Constant::try_from(shift_amount) else {
        return false;
    };
    // The lambda: `dyn_cast_or_null<ConstantInt>(C)`, then `ult` against the
    // `ConstantInt`'s own width.
    let in_range = |lane: Option<Constant<'ctx, B, C>>| {
        lane.is_some_and(|lane| match lane.kind() {
            ConstantKind::Data(ConstantDataKind::Int(int)) => {
                let amount = int.ap_int();
                amount.unsigned_cmp_u64(u64::from(amount.bit_width())) == Ordering::Less
            }
            _ => false,
        })
    };
    match constant.ty().data() {
        // A vector stored in one slot asks its one lane, which every lane is
        // (D40).
        TypeData::FixedVector { n, .. } => (0..constant.lanes_to_ask(n.get()))
            .all(|index| in_range(constant.aggregate_element(index))),
        TypeData::ScalableVector { .. } => false,
        _ => in_range(Some(constant)),
    }
}

/// Ports the `InsertElement` / `ExtractElement` arm's bounds test, the negation
/// of `!Idx || Idx->getValue().uge(VTy->getElementCount().getKnownMinValue())`:
/// `index` is a `ConstantInt` below `vector`'s known minimum length. A
/// scalable vector is at least that long, so a lane below it is in range there
/// as in a fixed-width one.
fn lane_index_known_in_range<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    vector: Option<Value<'ctx, B, C>>,
    index: Option<Value<'ctx, B, C>>,
) -> bool {
    let Some((_, lanes, _)) = vector.and_then(|vector| vector.ty().data().as_vector()) else {
        return false;
    };
    argument_constant(index)
        .is_some_and(|idx| idx.limited_value(u64::from(lanes.get())) < u64::from(lanes.get()))
}

/// True when the call/invoke/callbr's return carries `noundef`,
/// `dereferenceable` or `dereferenceable_or_null`, on the call site or on the
/// function it calls.
///
/// Ports the `dyn_cast<CallBase>` arm of `isGuaranteedNotToBeUndefOrPoison`,
/// `CB->hasRetAttr(Attribute::NoUndef) ||
/// CB->hasRetAttr(Attribute::Dereferenceable) ||
/// CB->hasRetAttr(Attribute::DereferenceableOrNull)`, which accepts all three
/// because the two dereferenceability attributes imply `noundef`. Each
/// `hasRetAttr` is [`CallBaseParts::has_return_attribute`], the routine
/// `canCreateUndefOrPoison`'s `CallBase` arm asks of `noundef` alone.
fn call_return_is_well_defined<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    kind: &InstructionKindData,
) -> bool {
    CallBaseParts::of(anchor.module.context(), kind).is_some_and(|call| {
        call.has_return_attribute(anchor.module, AttrKind::NoUndef)
            || call.has_return_attribute(anchor.module, AttrKind::Dereferenceable)
            || call.has_return_attribute(anchor.module, AttrKind::DereferenceableOrNull)
    })
}

/// Ports `llvm::propagatesPoison(const Use &)`: does poison in the
/// `operand_index`-th operand of `user` make the result poison?
///
/// Upstream takes a `Use`, which names both the user and the operand position.
/// llvmkit has no `Use` type — operands are read positionally — so the pair is
/// spelled out.
pub fn propagates_poison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    user: Value<'ctx, B, C>,
    operand_index: usize,
) -> bool {
    let ValueKindData::Instruction(inst) = &user.data().kind else {
        return false;
    };
    match &inst.kind {
        InstructionKindData::Freeze(_)
        | InstructionKindData::Phi(_)
        | InstructionKindData::Invoke(_) => false,
        // Only the condition propagates; an unselected arm's poison does not.
        InstructionKindData::Select(_) => operand_index == 0,
        InstructionKindData::Call(_) => false,
        InstructionKindData::Icmp(_)
        | InstructionKindData::Fcmp(_)
        | InstructionKindData::Gep(_) => true,
        // Upstream's `default`: binary, unary and cast operators propagate.
        other => {
            is_binary_operator_kind(other)
                || matches!(
                    other,
                    InstructionKindData::Fneg(_) | InstructionKindData::Cast(_)
                )
        }
    }
}

/// True when `kind` is one of LLVM's `BinaryOperator` opcodes.
fn is_binary_operator_kind(kind: &InstructionKindData) -> bool {
    binary_operator_parts(kind).is_some()
}

/// Return true when poison in `value_assumed_poison` implies poison in
/// `value`. Ports `llvm::impliesPoison`.
pub fn implies_poison<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value_assumed_poison: Value<'ctx, B, C>,
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    implies_poison_inner(value_assumed_poison, value, query, 0)
}

/// Ports the static `impliesPoison(ValAssumedPoison, V, Depth)`.
fn implies_poison_inner<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value_assumed_poison: Value<'ctx, B, C>,
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<bool> {
    // Upstream's `MaxDepth` here is 2, not the analysis-wide limit.
    const MAX_DEPTH: u32 = 2;

    if is_guaranteed_not_to_be_undef_or_poison(
        value_assumed_poison,
        query,
        0,
        UndefPoisonKind::PoisonOnly,
    )? {
        return Ok(true);
    }
    if directly_implies_poison(value_assumed_poison, value, 0) {
        return Ok(true);
    }
    if depth >= MAX_DEPTH {
        return Ok(false);
    }

    // If the assumed-poison value cannot create poison itself, then it is
    // poison only because an operand is, so recurse into every operand.
    let ValueKindData::Instruction(_) = &value_assumed_poison.data().kind else {
        return Ok(false);
    };
    if can_create_poison(value_assumed_poison, true) {
        return Ok(false);
    }
    for operand in operands_of(value_assumed_poison) {
        if !implies_poison_inner(operand, value, query, depth + 1)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Ports `directlyImpliesPoison`.
///
/// The `extractvalue` / `WithOverflowInst` arm is not ported: llvmkit does not
/// model the overflow intrinsics as a distinct instruction class, so the
/// pattern it matches cannot arise. Its absence only makes the answer weaker.
fn directly_implies_poison<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value_assumed_poison: Value<'ctx, B, C>,
    value: Value<'ctx, B, C>,
    depth: u32,
) -> bool {
    // boundary (F2): Task 27
    if value_assumed_poison.slot_trusting_same_module() == value.slot_trusting_same_module() {
        return true;
    }
    const MAX_DEPTH: u32 = 2;
    if depth >= MAX_DEPTH {
        return false;
    }
    let ValueKindData::Instruction(_) = &value.data().kind else {
        return false;
    };
    operands_of(value)
        .into_iter()
        .enumerate()
        .any(|(index, operand)| {
            propagates_poison(value, index)
                && directly_implies_poison(value_assumed_poison, operand, depth + 1)
        })
}

/// The SSA operands of `value`, as values. Empty for a non-instruction.
fn operands_of<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Vec<Value<'ctx, B, C>> {
    match &value.data().kind {
        ValueKindData::Instruction(inst) => inst
            .kind
            .operand_ids()
            .into_iter()
            .map(|slot| value_from_slot(value, slot))
            .collect(),
        _ => Vec::new(),
    }
}

/// Return true when `value` is guaranteed to be neither poison nor a value
/// derived from poison. Ports `llvm::isGuaranteedNotToBePoison`.
pub fn is_known_not_poison<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    is_guaranteed_not_to_be_undef_or_poison(value, query, 0, UndefPoisonKind::PoisonOnly)
}

/// Return true when `value` is guaranteed not to be undef.
/// Ports `llvm::isGuaranteedNotToBeUndef`.
pub fn is_known_not_undef<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    is_guaranteed_not_to_be_undef_or_poison(value, query, 0, UndefPoisonKind::UndefOnly)
}

/// Return true when `value` is guaranteed to be neither undef nor poison.
/// Ports `llvm::isGuaranteedNotToBeUndefOrPoison`.
pub fn is_known_not_undef_or_poison<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<bool> {
    is_guaranteed_not_to_be_undef_or_poison(value, query, 0, UndefPoisonKind::UndefOrPoison)
}

// --------------------------------------------------------------------------
// Constant ranges and overflow prediction
// --------------------------------------------------------------------------

/// The range of values `value` can take. Ports part of `llvm::computeConstantRange`.
///
/// `for_signed` selects the domain the range must not wrap in, which changes
/// which of two equally-correct answers is returned for a value whose sign is
/// unknown.
///
/// Ported: the depth cutoff, the constant arm, the `select` union, the
/// `Argument::getRange` arm and the `CallBase::getRange` intersection. Not
/// ported, each only widening the answer: `setLimitsForBinOp` for a binary
/// operator, `getRangeForIntrinsic`, `setLimitForFPToI`, the
/// `getRangeForSelectPattern` clamp on a `select`, the `!range` metadata
/// intersection (which [`compute_constant_range_including_known_bits`] picks
/// up through its known-bits half instead), and the `@llvm.assume` refinement.
/// `docs/future-work.md`, "`computeConstantRange` is a partial port", lists
/// them.
pub fn compute_constant_range<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    signedness: Signedness,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<ConstantRange> {
    compute_constant_range_inner(value, matches!(signedness, Signedness::Signed), query, 0)
}

fn compute_constant_range_inner<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    for_signed: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
) -> IrResult<ConstantRange> {
    let width = value_bit_width(value, query.data_layout()).unwrap_or(0);
    if depth >= query.max_depth() {
        return Ok(ConstantRange::full(width));
    }

    // A constant is its own one-element range.
    if let Some(constant) = argument_constant(Some(value)) {
        return Ok(ConstantRange::single(constant));
    }

    let mut range = ConstantRange::full(width);

    if let ValueKindData::Instruction(inst) = &value.data().kind {
        match &inst.kind {
            // A select is the union of its arms. Upstream additionally
            // intersects with `getRangeForSelectPattern`, which needs the
            // select-pattern matcher of tranche 4.
            InstructionKindData::Select(data) => {
                let true_range = compute_constant_range_inner(
                    value_from_slot(value, data.true_val.get()),
                    for_signed,
                    query,
                    depth + 1,
                )?;
                let false_range = compute_constant_range_inner(
                    value_from_slot(value, data.false_val.get()),
                    for_signed,
                    query,
                    depth + 1,
                )?;
                range = true_range.union_with(&false_range, preferred_for(for_signed));
            }
            _ => {
                // `setLimitsForBinOp`, `getRangeForIntrinsic` and
                // `setLimitForFPToI` are not ported (see the doc comment); the
                // range stays full.
            }
        }
    }
    // `} else if (const auto *A = dyn_cast<Argument>(V))
    //    if (std::optional<ConstantRange> Range = A->getRange()) CR = *Range;`
    if let Some(argument) = argument_range(value).filter(|argument| argument.bit_width() == width) {
        range = argument;
    }

    if let ValueKindData::Instruction(instruction) = &value.data().kind {
        // `if (auto *Range = IIQ.getMetadata(I, LLVMContext::MD_range))`:
        // not consulted here. llvmkit already reads that metadata inside
        // `compute_known_bits`, so
        // [`compute_constant_range_including_known_bits`] — the form every
        // caller in this module uses — picks it up through the known-bits half.
        //
        // `if (const auto *CB = dyn_cast<CallBase>(V)) if
        // (std::optional<ConstantRange> Range = CB->getRange()) CR =
        // CR.intersectWith(*Range);`, the default preferred type being
        // `Smallest`.
        if let Some(call) = CallBaseParts::of(value.module.context(), &instruction.kind)
            && let Some(call_range) = call.range(value.module)
            && call_range.bit_width() == width
        {
            range = range.intersect_with(&call_range, PreferredRangeType::Smallest);
        }
    }
    Ok(range)
}

/// `Argument::getRange()` (`Function.cpp`): `const Attribute RangeAttr =
/// getAttribute(llvm::Attribute::Range); if (RangeAttr.isValid()) return
/// RangeAttr.getRange(); return std::nullopt;`, the parameter's `range`
/// attribute on its function. `None` for any value that is no argument.
fn argument_range<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<ConstantRange> {
    let ValueKindData::Argument { parent_fn, slot } = &value.data().kind else {
        return None;
    };
    let ValueKindData::Function(function) = &value_from_slot(value, *parent_fn).data().kind else {
        return None;
    };
    function.attributes().range(AttrIndex::Param(*slot))
}

/// The range of `value`, refined by its known bits. Ports
/// `llvm::computeConstantRangeIncludingKnownBits`.
///
/// The two sources are independent — known bits can pin bits a range cannot
/// express, and a range can bound values the bits cannot — so upstream
/// intersects them, and so does this.
pub fn compute_constant_range_including_known_bits<
    'a,
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    value: Value<'ctx, B, C>,
    signedness: Signedness,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<ConstantRange> {
    let for_signed = matches!(signedness, Signedness::Signed);
    let from_bits = ConstantRange::from_known_bits(&compute_known_bits(value, query)?, signedness);
    let from_range = compute_constant_range(value, signedness, query)?;
    Ok(from_bits.intersect_with(&from_range, preferred_for(for_signed)))
}

/// Which over-approximation a signed or unsigned query prefers.
fn preferred_for(for_signed: bool) -> PreferredRangeType {
    if for_signed {
        PreferredRangeType::Signed
    } else {
        PreferredRangeType::Unsigned
    }
}

/// Whether `lhs + rhs` overflows unsigned. Ports
/// `llvm::computeOverflowForUnsignedAdd`.
pub fn compute_overflow_for_unsigned_add<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<OverflowResult> {
    let lhs_range = compute_constant_range_including_known_bits(lhs, Signedness::Unsigned, query)?;
    let rhs_range = compute_constant_range_including_known_bits(rhs, Signedness::Unsigned, query)?;
    Ok(lhs_range.unsigned_add_may_overflow(&rhs_range))
}

/// Whether `lhs + rhs` overflows signed. Ports
/// `llvm::computeOverflowForSignedAdd`.
///
/// Upstream has a second overload taking the `add` instruction itself, which
/// consults `computeKnownBitsFromContext` — assumption-driven refinement
/// llvmkit does not model. Only the value-pair form is ported; the extra
/// refinement can only turn `MayOverflow` into `NeverOverflows`, so its
/// absence is conservative.
pub fn compute_overflow_for_signed_add<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<OverflowResult> {
    let lhs_range = compute_constant_range_including_known_bits(lhs, Signedness::Signed, query)?;
    let rhs_range = compute_constant_range_including_known_bits(rhs, Signedness::Signed, query)?;
    Ok(lhs_range.signed_add_may_overflow(&rhs_range))
}

/// Whether `lhs - rhs` overflows unsigned. Ports
/// `llvm::computeOverflowForUnsignedSub`.
pub fn compute_overflow_for_unsigned_sub<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<OverflowResult> {
    let lhs_range = compute_constant_range_including_known_bits(lhs, Signedness::Unsigned, query)?;
    let rhs_range = compute_constant_range_including_known_bits(rhs, Signedness::Unsigned, query)?;
    Ok(lhs_range.unsigned_sub_may_overflow(&rhs_range))
}

/// Whether `lhs - rhs` overflows signed. Ports
/// `llvm::computeOverflowForSignedSub`.
pub fn compute_overflow_for_signed_sub<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<OverflowResult> {
    let lhs_range = compute_constant_range_including_known_bits(lhs, Signedness::Signed, query)?;
    let rhs_range = compute_constant_range_including_known_bits(rhs, Signedness::Signed, query)?;
    Ok(lhs_range.signed_sub_may_overflow(&rhs_range))
}

/// Whether `lhs * rhs` overflows unsigned. Ports
/// `llvm::computeOverflowForUnsignedMul`.
///
/// `is_nsw` carries the `mul nsw` promise: a signed-non-wrapping product of
/// two non-negative values cannot wrap unsigned either.
pub fn compute_overflow_for_unsigned_mul<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    is_nsw: bool,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<OverflowResult> {
    let lhs_range = compute_constant_range_including_known_bits(lhs, Signedness::Unsigned, query)?;
    let rhs_range = compute_constant_range_including_known_bits(rhs, Signedness::Unsigned, query)?;
    if is_nsw && lhs_range.is_all_non_negative() && rhs_range.is_all_non_negative() {
        return Ok(OverflowResult::NeverOverflows);
    }
    Ok(lhs_range.unsigned_mul_may_overflow(&rhs_range))
}

/// Whether `lhs * rhs` overflows signed. Ports
/// `llvm::computeOverflowForSignedMul`.
///
/// The reasoning is sign-bit counting rather than ranges: multiplying values
/// with `n` and `m` significant bits needs `n + m`, so enough leading sign
/// bits guarantees the product fits. Upstream credits *Hacker's Delight*.
pub fn compute_overflow_for_signed_mul<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Value<'ctx, B, C>,
    rhs: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> IrResult<OverflowResult> {
    let bit_width = value_bit_width(lhs, query.data_layout()).unwrap_or(0);
    // Under-estimating the sign-bit count only makes the answer more
    // conservative, which is why this is sound with llvmkit's partial
    // `compute_num_sign_bits`.
    let sign_bits =
        compute_num_sign_bits(lhs, query)?.saturating_add(compute_num_sign_bits(rhs, query)?);

    if sign_bits > bit_width.saturating_add(1) {
        return Ok(OverflowResult::NeverOverflows);
    }

    // Two counts leave no overflow possible: `bit_width + 1` and `bit_width`.
    // The second is hard to check, so upstream handles only the first.
    if sign_bits == bit_width.saturating_add(1) {
        // At this count the product overflows only when both operands are
        // negative and the true product is exactly the signed minimum, so one
        // non-negative operand rules it out.
        if compute_known_bits(lhs, query)?.is_non_negative()
            || compute_known_bits(rhs, query)?.is_non_negative()
        {
            return Ok(OverflowResult::NeverOverflows);
        }
    }
    Ok(OverflowResult::MayOverflow)
}

fn alloca_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &AllocaInstData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> KnownBits {
    let width = query.data_layout().pointer_size_in_bits(data.addr_space);
    let module = module_ref(value);
    // Upstream's `AllocaInst` always carries an alignment. One llvmkit leaves
    // unset defaults to the allocated type's ABI alignment, and an unsized
    // type has none to read, so nothing is known.
    let Ok(align) = query
        .data_layout()
        .value_or_abi_type_align(data.align, Type::new(data.allocated_ty, module))
    else {
        return KnownBits::unknown(width);
    };
    known_low_zero_bits(width, align)
}

fn known_low_zero_bits(width: u32, align: Align) -> KnownBits {
    KnownBits::from_zero_one(
        ApInt::low_bits_set(width, u32::from(align.log2_value())),
        ApInt::zero(width),
    )
    .unwrap_or_else(|_| KnownBits::unknown(width))
}

fn gep_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &GepInstData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let width = value_bit_width(value, query.data_layout()).unwrap_or(0);
    let ptr = value_from_slot(value, data.ptr.get());
    let ptr_known = compute_known_bits_inner(ptr, query, depth + 1, stack)?;
    let indices = data
        .indices
        .iter()
        .map(|index| value_from_slot(value, index.get()));
    gep_known_bits_from_values(
        GepKnownBitsInput {
            anchor: value,
            width,
            known: ptr_known,
            source_ty: data.source_ty,
            indices,
        },
        query,
        depth,
        stack,
    )
}

struct GepKnownBitsInput<'ctx, B, C, I>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    I: IntoIterator<Item = Value<'ctx, B, C>>,
{
    anchor: Value<'ctx, B, C>,
    width: u32,
    known: KnownBits,
    source_ty: TypeSlot,
    indices: I,
}

fn gep_known_bits_from_values<'a, 'ctx, B, C, I>(
    input: GepKnownBitsInput<'ctx, B, C, I>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    I: IntoIterator<Item = Value<'ctx, B, C>>,
{
    let GepKnownBitsInput {
        anchor,
        width,
        mut known,
        source_ty,
        indices,
    } = input;
    let addr_space = pointer_addr_space(anchor.ty()).unwrap_or(crate::AddressSpace::DEFAULT);
    let data_layout = query.data_layout();
    let index_width = data_layout.index_size_in_bits(addr_space);
    // Accumulate the constant indices in a separate variable to minimize the
    // number of calls to computeForAddSub.
    let mut acc_const_indices = ApInt::zero(index_width);
    let mut cursor = Some(GepTypeCursor::begin(Type::new(
        source_ty,
        module_ref(anchor),
    )));

    for index_value in indices {
        // TrailZ can only become smaller, short-circuit if we hit zero.
        if known.is_unknown() {
            break;
        }
        let index_slot = index_value.slot_trusting_same_module();
        // `GetElementPtrInst::getIndexedType` validated this walk when the GEP
        // was built; a walk that stops anyway proves nothing.
        let Some(step) = cursor else {
            return Ok(KnownBits::unknown(width));
        };
        let Some(indexed_ty) = step.indexed_type(index_slot) else {
            return Ok(KnownBits::unknown(width));
        };
        cursor = GepTypeCursor::after(indexed_ty);

        // Handle case when index is zero.
        if value_is_constant_zero(index_value) {
            continue;
        }

        if let Some(struct_ty) = step.struct_type() {
            // Handle struct member offset arithmetic.
            let Some(field) = step.struct_field(index_slot) else {
                return Ok(KnownBits::unknown(width));
            };
            // `uint64_t Offset = SL->getElementOffset(Idx)` is the implicit
            // `TypeSize` conversion, fatal on a scalable offset. Nothing is
            // known about such a field's address instead.
            // No layout where upstream's `StructLayout` constructor asserts
            // (D43 lists where): nothing is known. Only the field's offset
            // is read, which a layout always has, whatever the field's
            // sizedness.
            let Some(layout) = data_layout.struct_layout_of(erase_type(struct_ty)) else {
                return Ok(KnownBits::unknown(width));
            };
            let Some(field_offset) = layout.element_offset(field).fixed_value() else {
                return Ok(KnownBits::unknown(width));
            };
            acc_const_indices =
                acc_const_indices.wrapping_add(&ApInt::from_words(index_width, &[field_offset]));
            continue;
        }

        // Handle array index arithmetic. `if (!IndexedTy->isSized()) {
        // Known.resetAll(); break; }`, then the stride: the stride's `None`
        // is that guard, and covers an unsized struct with a layout, whose
        // `getTypeAllocSize` alone would answer. It still walks the type
        // twice, once for the proof and once for the size.
        let Some(stride) = step.sequential_element_stride(data_layout) else {
            known = KnownBits::unknown(width);
            break;
        };
        let stride_in_bytes = stride.known_min_value();
        if !stride.is_scalable() {
            // Fast path for constant offset.
            if let Some(index) = argument_constant(Some(index_value)) {
                acc_const_indices = acc_const_indices.wrapping_add(
                    &index
                        .sext_or_trunc(index_width)
                        .wrapping_mul(&ApInt::from_words(index_width, &[stride_in_bytes])),
                );
                continue;
            }
        }

        let index_bits = compute_known_bits_inner(index_value, query, depth + 1, stack)?
            .sext_or_trunc(index_width);
        // Multiply by current sizeof type.
        // &A[i] == A + i * sizeof(*A[i]).
        let scaling_factor = if stride.is_scalable() {
            // For scalable types the only thing we know about sizeof is that
            // this is a multiple of the minimum size.
            let mut factor = KnownBits::unknown(index_width);
            factor.mark_low_bits_zero(stride_in_bytes.trailing_zeros().min(index_width));
            factor
        } else {
            KnownBits::make_constant(ApInt::from_words(index_width, &[stride_in_bytes]))
        };
        add_gep_index_bits(
            &mut known,
            &KnownBits::mul(&index_bits, &scaling_factor),
            index_width,
            width,
        );
    }

    if !known.is_unknown() && !acc_const_indices.is_zero() {
        add_gep_index_bits(
            &mut known,
            &KnownBits::make_constant(acc_const_indices),
            index_width,
            width,
        );
    }
    Ok(known)
}

/// `CIndex && CIndex->isZeroValue()` for a `getelementptr` index, which is an
/// integer or a vector of them, so `isZeroValue` is `isNullValue`.
fn value_is_constant_zero<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> bool {
    matches!(value.data().kind, ValueKindData::Constant(_))
        && constant_id_is_null_value(value.module().core_ref(), value.slot_trusting_same_module())
}

fn add_gep_index_bits(
    known: &mut KnownBits,
    index_bits: &KnownBits,
    index_width: u32,
    pointer_width: u32,
) {
    if index_width == pointer_width {
        *known = KnownBits::add(known, index_bits);
    } else if index_width < pointer_width {
        let low = KnownBits::add(&known.trunc(index_width), index_bits);
        known.insert_bits(&low, 0);
    } else {
        *known = KnownBits::unknown(pointer_width);
    }
}

fn pointer_addr_space<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
) -> Option<crate::AddressSpace> {
    match ty.data() {
        TypeData::Pointer { addr_space } => Some(*addr_space),
        TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => {
            pointer_addr_space(Type::new(*elem, module_ref_from_type(ty)))
        }
        _ => None,
    }
}

fn extract_element_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &ExtractElementInstData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let vector = value_from_slot(value, data.vector.get());
    let Some(ElementCount {
        min: lanes,
        scalable: false,
    }) = vector.ty().data().element_count()
    else {
        return Ok(KnownBits::unknown(
            value_bit_width(value, query.data_layout()).unwrap_or(0),
        ));
    };
    let lanes = lanes.get();
    let index = value_from_slot(value, data.index.get());
    let demanded = argument_constant(Some(index))
        .and_then(|idx| idx.try_zext_u64())
        .and_then(|idx| u32::try_from(idx).ok())
        .filter(|idx| *idx < lanes)
        .map_or_else(
            || ApInt::all_ones(lanes),
            |idx| ApInt::one_bit_set(lanes, idx),
        );
    compute_known_bits_for_demanded(vector, &demanded, query, depth + 1, stack)
}

fn insert_element_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &InsertElementInstData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let Some(ElementCount {
        min: lanes,
        scalable: false,
    }) = value.ty().data().element_count()
    else {
        return Ok(KnownBits::unknown(
            value_bit_width(value, query.data_layout()).unwrap_or(0),
        ));
    };
    let lanes = lanes.get();
    let demanded = demanded_elements_for(value, query).unwrap_or_else(|| ApInt::all_ones(lanes));
    let mut demanded_vec = demanded.clone();
    let index = value_from_slot(value, data.index.get());
    let mut needs_element = true;
    if let Some(idx) = argument_constant(Some(index))
        .and_then(|idx| idx.try_zext_u64())
        .and_then(|idx| u32::try_from(idx).ok())
        .filter(|idx| *idx < lanes)
    {
        demanded_vec.clear_bit(idx);
        needs_element = demanded.bit(idx);
    }
    let mut known = KnownBits::unknown(value_bit_width(value, query.data_layout()).unwrap_or(0));
    known.set_all_conflict();
    if needs_element {
        known = compute_known_bits_inner(
            value_from_slot(value, data.value.get()),
            query,
            depth + 1,
            stack,
        )?;
        if known.is_unknown() {
            return Ok(known);
        }
    }
    if !demanded_vec.is_zero() {
        let vec_known = compute_known_bits_for_demanded(
            value_from_slot(value, data.vector.get()),
            &demanded_vec,
            query,
            depth + 1,
            stack,
        )?;
        known = known.intersect_with(&vec_known);
    }
    if known.has_conflict() {
        Ok(KnownBits::unknown(
            value_bit_width(value, query.data_layout()).unwrap_or(0),
        ))
    } else {
        Ok(known)
    }
}

/// Resolve a `shufflevector`'s operands and hand its mask to
/// [`shuffle_demanded_elements`], returning each source alongside the lanes it
/// is asked for.
///
/// Upstream's `getShuffleDemandedElts` takes a width and a mask, not an
/// instruction — its callers do this plumbing inline. Both of llvmkit's
/// callers need the same three steps (reject scalable operands, read the
/// demanded set, resolve the operand values), so they share them here rather
/// than in `vector_utils`, which stays a faithful port of the upstream
/// signature.
pub(crate) fn shuffle_source_demands<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &ShuffleVectorInstData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    allow_undefined_elements: bool,
) -> Option<ShuffleSourceDemands<'ctx, B, C>> {
    let lhs = value_from_slot(value, data.lhs.get());
    let rhs = value_from_slot(value, data.rhs.get());

    // `getShuffleDemandedElts`' first statement, on the **result** type:
    //
    //     if (isa<ScalableVectorType>(Shuf->getType())) {
    //       assert(DemandedElts == APInt(1, 1));
    //       DemandedLHS = DemandedRHS = DemandedElts;
    //       return true;
    //     }
    //
    // A scalable shuffle succeeds with both sources fully demanded, so the
    // caller recurses into the operands instead of answering "nothing known".
    // The `assert` holds because `computeKnownBits`' no-`DemandedElts` entry
    // point seeds `APInt(1, 1)` for anything that is not a `FixedVectorType`;
    // `ApInt::all_ones(1)` is that value, and it is spelled here because
    // `demanded_elements_for` answers `None` for a scalable vector rather than
    // carrying a width. Nothing downstream reads the width: every recursion
    // re-derives its own demanded set through `demanded_elements_for` /
    // `demanded_lanes`, and both answer `None` — or fall back — for a scalable
    // operand.
    let result_count = value.ty().data().element_count()?;
    if result_count.scalable {
        let demanded = ApInt::all_ones(1);
        return Some(ShuffleSourceDemands {
            lhs,
            lhs_demanded: demanded.clone(),
            rhs,
            rhs_demanded: demanded,
        });
    }

    let result_lanes = u32::try_from(data.mask.len()).ok()?;
    let demanded =
        demanded_elements_for(value, query).unwrap_or_else(|| ApInt::all_ones(result_lanes));
    // Both operands share a type, so one width describes each of them. The
    // `false` patterns are `cast<FixedVectorType>(Shuf->getOperand(0)->getType())`
    // — upstream's unchecked cast, which the guard above has already made
    // sound, spelled as a refusal because the repo bans runtime panics.
    let ElementCount {
        min: source_width,
        scalable: false,
    } = lhs.ty().data().element_count()?
    else {
        return None;
    };
    let source_width = source_width.get();
    let ElementCount {
        scalable: false, ..
    } = rhs.ty().data().element_count()?
    else {
        return None;
    };
    let demand = shuffle_demanded_elements(
        source_width,
        &data.mask,
        &demanded,
        allow_undefined_elements,
    )?;
    Some(ShuffleSourceDemands {
        lhs,
        lhs_demanded: demand.lhs,
        rhs,
        rhs_demanded: demand.rhs,
    })
}

/// A shuffle's two source operands and the lanes demanded of each: what
/// [`shuffle_source_demands`] resolves for its two callers.
pub(crate) struct ShuffleSourceDemands<'ctx, B: ModuleBrand, C: Capability> {
    pub(crate) lhs: Value<'ctx, B, C>,
    pub(crate) lhs_demanded: ApInt,
    pub(crate) rhs: Value<'ctx, B, C>,
    pub(crate) rhs_demanded: ApInt,
}

/// Ports `case Instruction::ShuffleVector:` of `computeKnownBits`.
///
/// The `getSplatValue` fast path runs first, as upstream's does. It is what
/// keeps a splat mask carrying poison lanes — `<0, poison, 0, 0>`, which
/// `m_ZeroMask` accepts — from being answered as "nothing known": the
/// demanded-lane path below sees a demanded poison lane and gives up, while
/// the splat match reads straight through to the scalar.
fn shuffle_vector_known_bits<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data: &ShuffleVectorInstData,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    // Upstream recurses through the `computeKnownBits` overload that takes no
    // `DemandedElts`, resetting the demanded set. `query` is passed along
    // unchanged here because the answer is the same: the splat is a scalar, and
    // `demanded_elements_for` yields `None` for anything that is not a vector.
    // The width agrees for the same reason `KnownBits` is per-element upstream —
    // `type_bit_width` recurses to a vector's element type.
    if let Some(splat) = splat_value(value) {
        return compute_known_bits_inner(splat, query, depth + 1, stack);
    }

    let width = value_bit_width(value, query.data_layout()).unwrap_or(0);
    let Some(ShuffleSourceDemands {
        lhs,
        lhs_demanded: lhs_demand,
        rhs,
        rhs_demanded: rhs_demand,
    }) = shuffle_source_demands(value, data, query, false)
    else {
        return Ok(KnownBits::unknown(width));
    };
    let mut known = KnownBits::unknown(width);
    known.set_all_conflict();
    if !lhs_demand.is_zero() {
        known = compute_known_bits_for_demanded(lhs, &lhs_demand, query, depth + 1, stack)?;
        if known.is_unknown() {
            return Ok(known);
        }
    }
    if !rhs_demand.is_zero() {
        let rhs_known = compute_known_bits_for_demanded(rhs, &rhs_demand, query, depth + 1, stack)?;
        known = known.intersect_with(&rhs_known);
    }
    if known.has_conflict() {
        Ok(KnownBits::unknown(width))
    } else {
        Ok(known)
    }
}

fn compute_known_bits_for_demanded<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    demanded: &ApInt,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    stack: &mut HashSet<ValueSlot>,
) -> IrResult<KnownBits> {
    let subquery = query.with_temporary_demanded_elements(demanded);
    compute_known_bits_inner(value, &subquery, depth, stack)
}

pub(crate) fn demanded_elements_for<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
) -> Option<ApInt> {
    let count = value.ty().data().element_count()?;
    if count.scalable {
        return None;
    }
    let lanes = count.min.get();
    Some(
        query
            .demanded_elements()
            .filter(|demanded| demanded.bit_width() == lanes)
            .cloned()
            .unwrap_or_else(|| ApInt::all_ones(lanes)),
    )
}

fn value_bit_width<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    dl: &DataLayout,
) -> Option<u32> {
    type_bit_width(value.ty(), dl)
}

/// The precondition `computeKnownBits` asserts, as a fallible width query.
///
/// Mirrors `assert((Ty->isIntOrIntVectorTy(BitWidth) ||
/// Ty->isPtrOrPtrVectorTy()) && "Not integer or pointer type!")`
/// (`ValueTracking.cpp`), spelled as an error because llvmkit takes no runtime
/// panics in production paths — the same trade the sibling `assert(Depth <=
/// MaxAnalysisRecursionDepth)` already gets in this routine.
///
/// [`type_bit_width`] answers `Some` for exactly integers, pointers and vectors
/// of either, so its `None` **is** upstream's condition. Deriving the guard
/// from the width query rather than writing a second predicate is deliberate:
/// two spellings of one condition drift, and the wrong answer this replaced
/// came from precisely that gap — the width was `None`, the caller substituted
/// `0`, and a zero-width `ApInt` made `KnownBits::is_zero` vacuously true.
fn require_int_or_pointer_width<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    dl: &DataLayout,
) -> IrResult<u32> {
    value_bit_width(value, dl).ok_or_else(|| IrError::NotIntOrPointerType {
        kind: value.ty().kind_label(),
    })
}

/// Ports the static `isGuaranteedNotToBeUndefOrPoison(V, AC, CtxI, DT, Depth,
/// Kind)` (`ValueTracking.cpp`).
///
/// Its `dyn_cast<Operator>` arm takes a constant expression as well as an
/// instruction ([`OperatorRef`]), and llvmkit's compact constants answer there
/// as the expressions they print as. The expressions those print inside
/// themselves are not stored. [`unstored_expression_is_well_defined`] answers
/// them through the same arms, and the dominating-condition loop compares a
/// condition with one as the expression it is ([`ConditionTarget`]).
///
/// One of upstream's arms is **not** ported, and can only make the answer weaker
/// — a `false` where upstream proves `true` — so no caller is misled: the
/// `@llvm.assume` arm (`getKnowledgeValidInContext`), which needs an
/// `AssumptionCache`.
///
/// There is no arm upstream does not have. One used to be here — a shift whose
/// amount known bits proved in range was reported not poison, where
/// `shiftAmountKnownInRange` demands a literal constant — and it was deleted
/// as an invention inside a port (D11). It took a known-bits cycle set with it:
/// this routine never inserted into that set, only threaded it down to the one
/// `compute_known_bits_inner` call the arm made, and upstream bounds this walk
/// with `Depth` alone.
fn is_guaranteed_not_to_be_undef_or_poison<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    kind: UndefPoisonKind,
) -> IrResult<bool> {
    if depth >= query.max_depth() {
        return Ok(false);
    }

    match &value.data().kind {
        ValueKindData::MetadataAsValue(_) => return Ok(false),
        ValueKindData::Argument { parent_fn, slot } => {
            if argument_is_well_defined(value, *parent_fn, *slot) {
                return Ok(true);
            }
        }
        ValueKindData::Constant(constant) => {
            if let Some(answer) = constant_is_well_defined(value, constant, kind) {
                return Ok(answer);
            }
        }
        _ => {}
    }

    // An allocated object or a null pointer is always well defined.
    //
    // The strip is upstream's, and load-bearing: it peels a zero-offset
    // `inbounds` getelementptr, which would otherwise be poison-capable, and
    // the guarantee that it is not comes precisely from the stripped pointer
    // being an allocated object or null.
    let stripped = strip_pointer_casts_same_representation(value);
    if matches!(
        &stripped.data().kind,
        ValueKindData::GlobalVariable(_)
            | ValueKindData::Function(_)
            | ValueKindData::Constant(ConstantData::PointerNull)
    ) || matches!(
        instruction_kind(stripped),
        Some(InstructionKindData::Alloca(_))
    ) {
        return Ok(true);
    }

    // `if (auto *Opr = dyn_cast<Operator>(V))`: an instruction or a constant
    // expression. Only the arms inside it are restricted to an operator; the
    // load, `programUndefinedIfUndefOrPoison` and dominating-condition arms
    // after it run for every value the arms before it leave.
    if let Some(operator) = operator_ref(value) {
        // A freeze can never be undef or poison.
        if let OperatorRef::Instruction(InstructionData {
            kind: InstructionKindData::Freeze(_),
            ..
        }) = operator
        {
            return Ok(true);
        }
        // Nor can a call whose return is annotated `noundef`, `dereferenceable`
        // or `dereferenceable_or_null` — the latter two imply the first.
        if let OperatorRef::Instruction(instruction) = operator
            && call_return_is_well_defined(value, &instruction.kind)
        {
            return Ok(true);
        }

        if operator_is_well_defined_by_its_operands(value, operator, query, depth, kind)? {
            return Ok(true);
        }
    }

    // `if (auto *I = dyn_cast<LoadInst>(V))`: a load carrying `!noundef`,
    // `!dereferenceable` or `!dereferenceable_or_null` is well defined by
    // declaration.
    if matches!(instruction_kind(value), Some(InstructionKindData::Load(_)))
        && load_metadata_asserts_well_defined(value)
    {
        return Ok(true);
    }

    if program_undefined_for_value(value, !kind.includes_undef()) {
        return Ok(true);
    }

    let target = ConditionTarget::Stored(value.slot_trusting_same_module());
    if dominating_condition_proves_well_defined(value, target, query, kind) {
        return Ok(true);
    }

    Ok(false)
}

/// The `if (!::canCreateUndefOrPoison(Opr, Kind, true))` block of
/// `isGuaranteedNotToBeUndefOrPoison`'s operator arm: an operator that creates
/// neither is well defined when its operands are — every incoming value of a
/// phi, the splatted value of a `shufflevector` instruction that is a splat,
/// and otherwise every operand `Opr->operands()` lists, each asked one level
/// deeper.
fn operator_is_well_defined_by_its_operands<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    operator: OperatorRef<'ctx>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    kind: UndefPoisonKind,
) -> IrResult<bool> {
    if can_create_undef_or_poison_kind(value, kind, true) {
        return Ok(false);
    }
    if let OperatorRef::Instruction(InstructionData {
        kind: InstructionKindData::Phi(data),
        ..
    }) = operator
    {
        // Upstream evaluates each incoming value at its edge's terminator;
        // llvmkit has no per-edge context, so the incoming value is evaluated
        // where it stands. That can only weaken the answer.
        let incoming = data.incoming.borrow();
        for (operand, _) in incoming.iter() {
            if operand.get() == value.slot_trusting_same_module() {
                continue;
            }
            if !is_guaranteed_not_to_be_undef_or_poison(
                value_from_slot(value, operand.get()),
                query,
                depth + 1,
                kind,
            )? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    // `isa<ShuffleVectorInst>(Opr) ? getSplatValue(Opr) : nullptr` — an
    // instruction only; a `shufflevector` expression takes the operand walk.
    if let OperatorRef::Instruction(InstructionData {
        kind: InstructionKindData::ShuffleVector(_),
        ..
    }) = operator
        && let Some(splat) = splat_value(value)
    {
        // For a splat, only the value being splatted has to be checked.
        return is_guaranteed_not_to_be_undef_or_poison(splat, query, depth + 1, kind);
    }
    operands_are_well_defined(value, operator_operands(operator), query, depth + 1, kind)
}

/// An operand of an operator, as `Opr->operands()` lists it.
#[derive(Clone, Copy)]
enum OperatorOperand {
    /// A value llvmkit stores.
    Stored(ValueSlot),
    /// A `ConstantInt` a compact expression keeps as a number: a
    /// `GepOffset`'s offset, a `SymbolDeltaPlus`'s addend, or the lane index
    /// of a splat's `insertelement`.
    Int,
    /// A splat's `poison` vector.
    Poison,
    /// An expression a compact expression prints inside itself.
    Unstored(UnstoredExpression),
}

/// An expression a compact expression prints inside itself. Upstream builds
/// each as a uniqued constant; llvmkit stores none of them.
#[derive(Clone, Copy)]
enum UnstoredExpression {
    /// `ptrtoint (ptr @global to i64)`, each operand of a symbol difference.
    PtrToInt { global: ValueSlot },
    /// The symbol difference a `SymbolDeltaPlus` adds to.
    SymbolDelta { hi: ValueSlot, lo: ValueSlot },
}

/// `Opr->operands()`.
///
/// A `shufflevector` expression's mask is no operand upstream:
/// `ShuffleVectorConstantExpr` has two, and keeps the mask beside them.
/// llvmkit stores it as a third, so it is left out here.
fn operator_operands(operator: OperatorRef<'_>) -> Vec<OperatorOperand> {
    match operator {
        OperatorRef::Instruction(instruction) => instruction
            .kind
            .operand_ids()
            .into_iter()
            .map(OperatorOperand::Stored)
            .collect(),
        OperatorRef::Expression(expression) => {
            let count = if expression.opcode == ConstantExprOpcode::ShuffleVector {
                2
            } else {
                expression.operands.len()
            };
            expression
                .operands
                .iter()
                .take(count)
                .copied()
                .map(OperatorOperand::Stored)
                .collect()
        }
        OperatorRef::GlobalOffset { base } => {
            vec![OperatorOperand::Stored(base), OperatorOperand::Int]
        }
        OperatorRef::SymbolDelta { hi, lo } => vec![
            OperatorOperand::Unstored(UnstoredExpression::PtrToInt { global: hi }),
            OperatorOperand::Unstored(UnstoredExpression::PtrToInt { global: lo }),
        ],
        OperatorRef::SymbolDeltaPlus { hi, lo } => vec![
            OperatorOperand::Unstored(UnstoredExpression::SymbolDelta { hi, lo }),
            OperatorOperand::Int,
        ],
        OperatorRef::ScalableSplat { insert } => {
            vec![OperatorOperand::Stored(insert), OperatorOperand::Poison]
        }
    }
}

/// `all_of(Opr->operands(), OpCheck)`, each operand asked at `depth`.
fn operands_are_well_defined<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    operands: Vec<OperatorOperand>,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    kind: UndefPoisonKind,
) -> IrResult<bool> {
    for operand in operands {
        if !operand_is_well_defined(anchor, operand, query, depth, kind)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `OpCheck(Op)`: the routine, asked about `operand` at `depth`.
fn operand_is_well_defined<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    operand: OperatorOperand,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    kind: UndefPoisonKind,
) -> IrResult<bool> {
    match operand {
        OperatorOperand::Stored(slot) => is_guaranteed_not_to_be_undef_or_poison(
            value_from_slot(anchor, slot),
            query,
            depth,
            kind,
        ),
        // The depth test, then the constant arm's `isa<ConstantInt>(C)`.
        OperatorOperand::Int => Ok(depth < query.max_depth()),
        // The depth test, then the constant arm's `if (isa<PoisonValue>(C))
        // return !includesPoison(Kind);`.
        OperatorOperand::Poison => Ok(depth < query.max_depth() && !kind.includes_poison()),
        OperatorOperand::Unstored(expression) => {
            unstored_expression_is_well_defined(anchor, expression, query, depth, kind)
        }
    }
}

/// The routine, asked at `depth` about an expression a compact expression
/// prints inside itself.
///
/// Its arms, in order: the depth test. No argument arm. The constant arm
/// answers none of them: none is a `ConstantInt`, a global variable, a
/// `ConstantFP`, a null or a function; the two casts are no vector; and
/// `getSplatValue` answers the `insertelement` `nullptr`, since only the
/// `shufflevector` of the splat is one. The strip leaves an integer and a
/// vector as they are. In the operator arm, none is a `freeze` or a call, and
/// `canCreateUndefOrPoison` answers each `false`: a `ptrtoint` is a cast, a
/// `sub` without flags a binary operator, and an `insertelement` at lane 0 is
/// in range of any vector. So the operand walk decides.
///
/// Where the walk fails, the arms after it run as they run for any value. None
/// of these is a load, and `programUndefinedIfUndefOrPoison` scans from an
/// instruction or an argument only, so neither proves one. The
/// dominating-condition loop compares each condition with the expression as
/// the expression it is ([`ConditionTarget`]), so it finds a stored constant
/// that is the same `ptrtoint` or `sub`. The `insertelement` takes no loop: it
/// is a scalable vector, which no `br` or `switch` takes as its condition, and
/// no instruction that propagates poison from its operand turns one into an
/// `i1` (`propagatesPoison`'s arms are binary, unary and cast operators,
/// `icmp`, `fcmp` and `getelementptr`, each with a vector result here).
fn unstored_expression_is_well_defined<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    expression: UnstoredExpression,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    depth: u32,
    kind: UndefPoisonKind,
) -> IrResult<bool> {
    if depth >= query.max_depth() {
        return Ok(false);
    }
    let operands = match expression {
        UnstoredExpression::PtrToInt { global } => vec![OperatorOperand::Stored(global)],
        UnstoredExpression::SymbolDelta { hi, lo } => vec![
            OperatorOperand::Unstored(UnstoredExpression::PtrToInt { global: hi }),
            OperatorOperand::Unstored(UnstoredExpression::PtrToInt { global: lo }),
        ],
    };
    if operands_are_well_defined(anchor, operands, query, depth + 1, kind)? {
        return Ok(true);
    }
    let target = match expression {
        UnstoredExpression::PtrToInt { global } => ConditionTarget::PtrToInt { global },
        UnstoredExpression::SymbolDelta { hi, lo } => ConditionTarget::SymbolDelta { hi, lo },
    };
    Ok(dominating_condition_proves_well_defined(
        anchor, target, query, kind,
    ))
}

/// Whether a `load` carries `!noundef`, `!dereferenceable` or
/// `!dereferenceable_or_null`.
///
/// Ports the `dyn_cast<LoadInst>` arm's `hasMetadata` triple. The two
/// dereferenceability kinds imply `noundef`, which is why upstream accepts any
/// of the three.
fn load_metadata_asserts_well_defined<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> bool {
    let ValueKindData::Instruction(instruction) = &value.data().kind else {
        return false;
    };
    let metadata = instruction.metadata();
    [
        MetadataAttachmentKind::NoUndef,
        MetadataAttachmentKind::Dereferenceable,
        MetadataAttachmentKind::DereferenceableOrNull,
    ]
    .iter()
    .any(|kind| metadata.get(kind).is_some())
}

/// Whether a branch or switch condition on a block dominating the query's
/// context instruction proves `value` well defined.
///
/// Ports the `Dominator = DNode->getIDom()` loop of
/// `isGuaranteedNotToBeUndefOrPoison`: if `value` is used as a branch condition
/// before control reaches the context instruction, then reaching that point at
/// all means `value` was neither undef nor poison.
///
/// ```text
///   br i1 %v, label %then, label %else
/// then:
///   ; %v cannot be undef or poison here
/// ```
///
/// Upstream walks the idom chain; llvmkit enumerates the same set through
/// [`DominatorTree::strictly_dominating_blocks`], which is order-independent
/// and gives the same answer because the loop is a pure existential. Upstream's
/// two early `return false`s — no context instruction or dominator tree, and an
/// unreachable context block — are `false` here rather than early returns,
/// because llvmkit has one more arm after this point.
///
/// `anchor` is any value of the module; `target` is upstream's `V`
/// ([`ConditionTarget`]), the value itself or an expression a compact constant
/// prints but llvmkit does not store.
fn dominating_condition_proves_well_defined<'a, 'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    target: ConditionTarget,
    query: &ValueTrackingQuery<'a, 'ctx, B>,
    kind: UndefPoisonKind,
) -> bool {
    let Some(context) = query.context_instruction() else {
        return false;
    };
    let Some(dominator_tree) = query.dominator_tree() else {
        return false;
    };
    let Some(context_block) = dominator_tree.context_block(context, anchor.module.id()) else {
        return false;
    };

    // Purely a compile-time guard upstream: the walk can be skipped when the
    // question includes undef and the value is not an integer.
    if kind.includes_undef() && !condition_target_is_integer(anchor, target) {
        return false;
    }

    for block in dominator_tree.strictly_dominating_blocks(context_block) {
        let Some(terminator) = block_terminator(anchor, block, dominator_tree) else {
            continue;
        };
        let Some(condition) = branch_or_switch_condition(terminator) else {
            continue;
        };
        // `if (Cond == V) return true;`
        if is_condition_target(anchor, condition, target) {
            return true;
        }
        // For poison — but not undef, which does not propagate eagerly — a
        // condition *built from* the value is enough, provided the operand
        // position propagates poison.
        if kind.includes_undef() {
            continue;
        }
        // Upstream asks `isa<Operator>(Cond)`, which a constant expression
        // passes too. Its operand positions propagate poison only when it is a
        // `getelementptr` (`propagatesPoison`'s `default` asks
        // `isa<BinaryOperator>`, `isa<UnaryOperator>` and `isa<CastInst>`,
        // which no expression is), and a `getelementptr` is a pointer, which no
        // `br` or `switch` takes as its condition. So only an instruction
        // condition can answer here.
        let condition = value_from_slot(anchor, condition);
        let Some(condition_kind) = instruction_kind(condition) else {
            continue;
        };
        let propagates = condition_kind
            .operand_ids()
            .iter()
            .enumerate()
            .any(|(index, operand)| {
                is_condition_target(anchor, *operand, target) && propagates_poison(condition, index)
            });
        if propagates {
            return true;
        }
    }
    false
}

/// Upstream's `V` in the dominating-condition loop of
/// `isGuaranteedNotToBeUndefOrPoison`: the value the loop compares each
/// condition, and each operand of one, with.
///
/// Upstream uniques constants, so `Cond == V` holds of a condition that is the
/// same expression, however it was built. A stored value is compared by slot.
/// An expression that a compact symbol difference prints but llvmkit does not
/// store is compared with each stored constant as the expression it is, in each
/// spelling llvmkit stores that expression in.
#[derive(Clone, Copy)]
enum ConditionTarget {
    /// A value llvmkit stores.
    Stored(ValueSlot),
    /// `ptrtoint (ptr @global to i64)`, an operand of a symbol difference.
    PtrToInt { global: ValueSlot },
    /// The symbol difference a `SymbolDeltaPlus` adds to: `sub (i64 ptrtoint
    /// (ptr @hi to i64), i64 ptrtoint (ptr @lo to i64))`.
    SymbolDelta { hi: ValueSlot, lo: ValueSlot },
}

/// `V->getType()->isIntegerTy()`, for the loop's compile-time guard. Both
/// unstored expressions are `i64`.
fn condition_target_is_integer<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    target: ConditionTarget,
) -> bool {
    match target {
        ConditionTarget::Stored(slot) => matches!(
            value_from_slot(anchor, slot).ty().kind(),
            TypeKind::Integer { .. }
        ),
        ConditionTarget::PtrToInt { .. } | ConditionTarget::SymbolDelta { .. } => true,
    }
}

/// `Cond == V`, or `V == U` for an operand `U` of a condition: whether the value
/// at `slot` is `target`.
fn is_condition_target<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    slot: ValueSlot,
    target: ConditionTarget,
) -> bool {
    match target {
        // context_block admitted the tree against the target's module.
        ConditionTarget::Stored(stored) => slot == stored,
        ConditionTarget::PtrToInt { global } => stores_ptr_to_int_of(anchor, slot, global),
        ConditionTarget::SymbolDelta { hi, lo } => stores_symbol_delta_of(anchor, slot, hi, lo),
    }
}

/// Whether the constant at `slot` is `ptrtoint (ptr @global to i64)`: a
/// `ptrtoint` expression of type `i64` whose operand names `global`.
fn stores_ptr_to_int_of<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    slot: ValueSlot,
    global: ValueSlot,
) -> bool {
    let module = module_ref(anchor);
    let data = module.value_data(slot);
    let ValueKindData::Constant(ConstantData::Expr(expression)) = &data.kind else {
        return false;
    };
    expression.opcode == ConstantExprOpcode::PtrToInt
        && is_i64(anchor, data.ty)
        && matches!(
            expression.operands.as_ref(),
            [operand] if names_global(anchor, *operand, global)
        )
}

/// Whether the constant at `slot` is the symbol difference of `hi` and `lo`:
/// the compact form of it (a `SymbolDelta`, or a `SymbolDeltaPlus` whose zero
/// addend `Constant::kind` reads as the `sub` itself), or a stored `sub`
/// expression of type `i64` without `nuw` or `nsw` over `ptrtoint (ptr @hi to
/// i64)` and `ptrtoint (ptr @lo to i64)`.
fn stores_symbol_delta_of<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    slot: ValueSlot,
    hi: ValueSlot,
    lo: ValueSlot,
) -> bool {
    let module = module_ref(anchor);
    let data = module.value_data(slot);
    match &data.kind {
        ValueKindData::Constant(
            ConstantData::SymbolDelta { hi_id, lo_id }
            | ConstantData::SymbolDeltaPlus {
                hi_id,
                lo_id,
                addend: 0,
            },
        ) => *hi_id == hi && *lo_id == lo,
        ValueKindData::Constant(ConstantData::Expr(expression)) => {
            expression.opcode == ConstantExprOpcode::Sub
                && is_i64(anchor, data.ty)
                && !expression_has_poison_generating_flags(expression)
                && matches!(
                    expression.operands.as_ref(),
                    [minuend, subtrahend]
                        if stores_ptr_to_int_of(anchor, *minuend, hi)
                            && stores_ptr_to_int_of(anchor, *subtrahend, lo)
                )
        }
        _ => false,
    }
}

/// Whether the value at `slot` is the global `global`: the global itself, or
/// the constant pointer ([`ConstantData::GlobalValueRef`]) that wraps it as an
/// operand.
fn names_global<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    slot: ValueSlot,
    global: ValueSlot,
) -> bool {
    slot == global
        || matches!(
            &module_ref(anchor).value_data(slot).kind,
            ValueKindData::Constant(ConstantData::GlobalValueRef { value }) if *value == global
        )
}

/// Whether `ty` is `i64`.
fn is_i64<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    ty: TypeSlot,
) -> bool {
    Type::new(ty, module_ref(anchor)).kind() == TypeKind::Integer { bits: 64 }
}

/// The terminator of `block`, as a value.
fn block_terminator<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    block: ValueSlot,
    tree: &DominatorTree,
) -> Option<Value<'ctx, B, C>> {
    let module = module_ref(anchor);
    let ValueKindData::BasicBlock(data) = &module.live_value_data(block).ok()?.kind else {
        return None;
    };
    if !tree.describes(module.id(), data.parent_id()?) {
        return None;
    }
    let terminator = data.instructions.borrow().last()?;
    Some(value_from_slot(anchor, terminator))
}

/// The condition of a conditional `br` or a `switch`. Ports the
/// `dyn_cast_or_null<BranchInst>` / `dyn_cast_or_null<SwitchInst>` pair of the
/// dominating-condition walk.
fn branch_or_switch_condition<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    terminator: Value<'ctx, B, C>,
) -> Option<ValueSlot> {
    match instruction_kind(terminator)? {
        InstructionKindData::Br(data) => match &*data.kind.borrow() {
            BranchKind::Unconditional(_) => None,
            BranchKind::Conditional { cond, .. } => Some(cond.get()),
        },
        InstructionKindData::Switch(data) => Some(data.cond.get()),
        _ => None,
    }
}

/// The `dyn_cast<Argument>` arm: `noundef`, `dereferenceable` and
/// `dereferenceable_or_null` each imply a well-defined parameter.
fn argument_is_well_defined<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    parent_fn: ValueSlot,
    slot: u32,
) -> bool {
    let function = value_from_slot(anchor, parent_fn);
    let ValueKindData::Function(data) = &function.data().kind else {
        return false;
    };
    let attributes = data.attributes();
    attributes
        .get(AttrIndex::Param(slot))
        .is_some_and(|stored| stored.iter().any(is_well_defined_attribute))
}

/// The three attributes upstream reads as "this operand is well defined".
fn is_well_defined_attribute(attribute: &AttributeStored) -> bool {
    matches!(
        attribute,
        AttributeStored::Enum(AttrKind::NoUndef)
            | AttributeStored::Int(AttrKind::Dereferenceable, _)
            | AttributeStored::Int(AttrKind::DereferenceableOrNull, _)
    )
}

/// The `if (auto *C = dyn_cast<Constant>(V))` arm of
/// `isGuaranteedNotToBeUndefOrPoison`, in its order. `None` falls through to
/// the rest of the routine, as upstream's arm does for a constant it does not
/// answer: an aggregate that is no vector, a vector constant expression that
/// is no splat of a `ConstantInt` or `ConstantFP`, and every other constant
/// expression.
fn constant_is_well_defined<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    constant: &ConstantData,
    kind: UndefPoisonKind,
) -> Option<bool> {
    let handle = Constant::try_from(value).ok()?;
    match handle.kind() {
        // `if (isa<PoisonValue>(C)) return !includesPoison(Kind);`
        ConstantKind::Data(ConstantDataKind::Undef(Undefined::Poison)) => {
            return Some(!kind.includes_poison());
        }
        // `if (isa<UndefValue>(C)) return !includesUndef(Kind);`
        ConstantKind::Data(ConstantDataKind::Undef(Undefined::Undef)) => {
            return Some(!kind.includes_undef());
        }
        _ => {}
    }
    // `if (isa<ConstantInt>(C) || isa<GlobalVariable>(C) || isa<ConstantFP>(C)
    // || isa<ConstantPointerNull>(C) || isa<Function>(C)) return true;` — a
    // `GlobalValueRef` wraps a global variable or a function only
    // (`docs/divergences.md` D3); an alias or ifunc is its own slot.
    if matches!(
        constant,
        ConstantData::Int(_)
            | ConstantData::GlobalValueRef { .. }
            | ConstantData::Float(_)
            | ConstantData::PointerNull
    ) {
        return Some(true);
    }
    // `if (C->getType()->isVectorTy()) {`
    if !value.ty().is_vector() {
        return None;
    }
    if matches!(handle.kind(), ConstantKind::Expr(_)) {
        // Scalable vectors can use a ConstantExpr to build a splat.
        let splat = handle.splat_value(false)?;
        return matches!(
            splat.kind(),
            ConstantKind::Data(ConstantDataKind::Int(_) | ConstantDataKind::Float(_))
        )
        .then_some(true);
    }
    if kind.includes_undef()
        && contains_undefined_element(handle, |element| {
            matches!(
                element.kind(),
                ConstantKind::Data(ConstantDataKind::Undef(Undefined::Undef))
            )
        })
    {
        return Some(false);
    }
    if kind.includes_poison() && contains_undefined_element(handle, is_poison) {
        return Some(false);
    }
    Some(!contains_constant_expression(handle))
}

/// Ports the static `containsUndefinedElement(C, HasFn)` (`Constants.cpp`),
/// under `Constant::containsUndefElement` and `containsPoisonElement`: a
/// vector that `has` itself, or a fixed-width one with a lane `has` holds
/// for. A `ConstantAggregateZero` and a scalable vector have no such lane.
fn contains_undefined_element<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
    has: impl Fn(Constant<'ctx, B, C>) -> bool,
) -> bool {
    let Some((_, lanes, scalable)) = constant.ty().data().as_vector() else {
        return false;
    };
    if has(constant) {
        return true;
    }
    if matches!(
        constant.kind(),
        ConstantKind::Data(ConstantDataKind::AggregateZero)
    ) {
        return false;
    }
    if scalable {
        return false;
    }
    // A vector stored in one slot asks its one lane, which every lane is
    // (D40).
    (0..constant.lanes_to_ask(lanes.get()))
        .any(|lane| constant.aggregate_element(lane).is_some_and(&has))
}

/// Ports `Constant::containsConstantExpression`: a fixed-width vector with a
/// constant-expression lane.
fn contains_constant_expression<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> bool {
    if matches!(
        constant.kind(),
        ConstantKind::Data(ConstantDataKind::Int(_) | ConstantDataKind::Float(_))
    ) {
        return false;
    }
    let TypeData::FixedVector { n, .. } = constant.ty().data() else {
        return false;
    };
    // A vector stored in one slot asks its one lane, which every lane is
    // (D40).
    (0..constant.lanes_to_ask(n.get())).any(|lane| {
        constant
            .aggregate_element(lane)
            .is_some_and(|element| matches!(element.kind(), ConstantKind::Expr(_)))
    })
}

fn type_bit_width<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
    dl: &DataLayout,
) -> Option<u32> {
    match ty.kind() {
        TypeKind::Integer { bits } => Some(bits),
        TypeKind::Pointer { addr_space } => Some(dl.pointer_size_in_bits(addr_space)),
        TypeKind::FixedVector | TypeKind::ScalableVector => {
            let (elem, _, _) = ty.data().as_vector()?;
            type_bit_width(Type::new(elem, module_ref_from_type(ty)), dl)
        }
        TypeKind::Void
        | TypeKind::Half
        | TypeKind::Bfloat
        | TypeKind::Float
        | TypeKind::Double
        | TypeKind::X86Fp80
        | TypeKind::Fp128
        | TypeKind::PpcFp128
        | TypeKind::X86Amx
        | TypeKind::WasmExnRef
        | TypeKind::Label
        | TypeKind::Metadata
        | TypeKind::Token
        | TypeKind::Function
        | TypeKind::Array
        | TypeKind::Struct
        | TypeKind::TargetExt => None,
    }
}

/// The value handle for `slot`, borrowing `anchor`'s module.
///
/// The analysis modules all walk operands as bare arena slots and need a
/// handle back; this is the one place that conversion lives. `anchor` supplies
/// the `ModuleRef`, so `slot` must belong to the same module — every caller
/// reads it out of `anchor`'s own instruction payload, which makes that true
/// by construction.
///
/// **Named for what it takes.** A `ValueSlot` is a crate-internal arena index,
/// not a public tagged `*Id`, and the repo's naming law keeps the two apart.
/// This was `value_from_id` while `pointer_analysis` and `demanded_bits` each
/// kept a byte-identical private copy under the correct name; all three are
/// now this one function.
pub(crate) fn value_from_slot<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    id: ValueSlot,
) -> Value<'ctx, B, C> {
    let module = module_ref(anchor);
    let data = module.value_data(id);
    Value::from_parts(id, module, data.ty)
}

/// The value's own module reference, at the value's capability — a handle
/// minted from it is navigation, so it keeps what the caller held.
fn module_ref<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> ModuleRef<'ctx, B, C> {
    value.module
}

/// The type's own module reference, at the type's capability; see
/// [`module_ref`].
fn module_ref_from_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
) -> ModuleRef<'ctx, B, C> {
    ty.module
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_layout::DataLayout;
    use crate::instruction::build_instruction_value;
    use crate::module::Module;
    use crate::{VectorType, lanes};

    fn fabricate_instruction<B: ModuleBrand>(
        m: &Module<B>,
        bb_id: ValueSlot,
        result_ty: TypeSlot,
        kind: InstructionKindData,
    ) -> ValueSlot {
        let core = m.core_ref();
        let value = build_instruction_value(result_ty, Some(bb_id), kind, None);
        // `IrBuilder::append_instruction`'s use registration, verbatim — see
        // the twin helper in `verifier.rs`.
        let operand_ids = match &value.kind {
            ValueKindData::Instruction(i) => {
                let mut ids = i.kind.operand_ids();
                ids.extend(i.kind.block_operand_ids());
                ids
            }
            _ => Vec::new(),
        };
        let edit = core
            .begin_semantic_edit()
            .expect("test fixture publication");
        let id = core.context().push_unlinked_fixture(value);
        for op in operand_ids {
            edit.add_use(op, crate::value::ValueUse::Instruction(id));
        }
        let ValueKindData::BasicBlock(bb_data) = &core.context().value_data(bb_id).kind else {
            panic!("fabricate_instruction: bb_id is not a basic block");
        };
        bb_data.instructions.write(&edit).push_back(id);
        edit.complete();
        id
    }

    fn fabricated_value<'ctx, B: ModuleBrand + 'ctx>(
        m: &'ctx Module<B>,
        id: ValueSlot,
        ty: TypeSlot,
    ) -> Value<'ctx, B> {
        Value::from_parts(id, m.capability_ref(), ty)
    }

    /// Mirrors `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsFromOperator`
    /// `getelementptr` handling: LLVM queries `DataLayout::getIndexTypeSizeInBits`
    /// with the GEP result type, whose pointer-vector element address space
    /// selects the index width.
    #[test]
    fn vector_gep_uses_element_pointer_address_space_for_index_width() -> crate::IrResult<()> {
        let mut m_owner = crate::module_new!("vt-vector-gep-as")?;
        let mut m_layout = m_owner.layout_token();
        let m = m_layout.module();
        m_layout.set_data_layout(DataLayout::parse("p1:64:64:64:32")?)?;
        let i8_ty = m.i8_type();
        let i32_ty = m.i32_type();
        let ptr1_ty = m.ptr_type_in::<1>();
        let ptr_vec_ty = VectorType::of(ptr1_ty, lanes::<2>());
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = m_layout
            .globals()
            .add_function_dyn("f", fn_ty, crate::Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut m_layout, "entry")?;

        let base = ptr_vec_ty.const_vector(m_layout.constants(), [ptr1_ty.const_null(); 2])?;
        let minus_one = i32_ty.const_int(-1_i32);
        let gep_ty = ptr_vec_ty.as_type();
        let gep_id = fabricate_instruction(
            m,
            entry.slot_trusting_same_module(),
            gep_ty.slot_trusting_same_module(),
            InstructionKindData::Gep(GepInstData::new(
                i8_ty.as_type().slot_trusting_same_module(),
                i8_ty.as_type().slot_trusting_same_module(),
                base.slot_trusting_same_module(),
                [minus_one.slot_trusting_same_module()],
                crate::GepNoWrapFlags::empty(),
            )),
        );
        let gep = fabricated_value(m, gep_id, gep_ty.slot_trusting_same_module());
        let dl = m.data_layout();
        let query = ValueTrackingQuery::new(&dl);

        assert_eq!(
            compute_known_bits(gep, &query)?.to_string(),
            "0000000000000000000000000000000011111111111111111111111111111111"
        );
        Ok(())
    }
}
