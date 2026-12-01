//! Underlying-object, pointer-base and constant-data analysis.
//!
//! Mirrors the `getUnderlyingObject` / `findAllocaForValue` /
//! `getConstantDataArrayInfo` slice of `llvm/lib/Analysis/ValueTracking.cpp`:
//! given a pointer, peel the address arithmetic off it, name the object it
//! refers to, and — when that object is a constant global — read what is in it.
//!
//! Split out of [`value_tracking`](crate::value_tracking) for the same reason
//! [`speculation`](crate::speculation) is: the question is different in kind.
//! Nothing here computes a bit; every function walks the def-use graph looking
//! for a base, or reads an initializer once it has one.
//!
//! # What is not modeled, and why
//!
//! - [`underlying_objects`] takes no `LoopInfo`. Upstream uses it for one
//!   refinement — refusing to look through a loop-header phi whose underlying
//!   object changes every iteration — and llvmkit has no loop analysis, so the
//!   phi is always looked through. That is also upstream's behaviour at its own
//!   default of `LI == nullptr`.
//! - [`find_inserted_value`] has no `InsertBefore`. Upstream's optional
//!   parameter lets it *synthesise* `insertvalue` instructions to rebuild a
//!   sub-aggregate; an analysis that edits the IR it is asked about has no
//!   place here, and `std::nullopt` is upstream's own default.
//! - [`constant_data_array_info`] does not port `ReadByteArrayFromGlobal`,
//!   the `ConstantFolding.cpp` helper that re-reads an arbitrary initializer as
//!   bytes. Only initializers that are already an array of the requested
//!   element width, or a zeroinitializer, are read. Declining to read narrows
//!   coverage; it never reads the wrong bytes.

use crate::addr_space::AddressSpace;
use crate::attributes::{AttrIndex, AttrKind};
use crate::capability::{Capability, Mutable};
use crate::constant::{
    Constant, ConstantData, ConstantExprData, ConstantExprFlags, ConstantExprOpcode,
    is_undef_or_poison,
};
use crate::constant_fold::global_is_interposable;
use crate::constant_folding::accumulate_constant_offset;
use crate::constants::global_value_type;
use crate::data_layout::DataLayout;
use crate::gep_no_wrap_flags::GepNoWrapFlags;
use crate::global_variable::GlobalVariable;
use crate::instr_types::{CallBaseParts, GepInstData, Opcode};
use crate::instruction::{InstructionKindData, InstructionView};
use crate::intrinsics::descriptor_for_callee;
use crate::module::{ModuleBrand, ModuleRef};
use crate::r#type::{Type, TypeKind};
use crate::value::{Value, ValueKindData, ValueSlot, ValueSlotAccess};
use crate::value_tracking::{returned_arg_operand, value_from_slot};
use crate::{ApInt, Branded, ValueId};
use std::collections::HashSet;

/// How many layers [`underlying_object`] peels before giving up.
///
/// Ports `llvm::MaxLookupSearchDepth` (`ValueTracking.h`), the default of every
/// `MaxLookup` parameter in this family.
pub const MAX_LOOKUP_SEARCH_DEPTH: u32 = 10;

/// How many distinct objects [`underlying_object_aggressive`] visits before
/// falling back. Ports its local `MaxVisited`.
const MAX_VISITED_AGGRESSIVE: usize = 8;

// --------------------------------------------------------------------------
// The single-object walk
// --------------------------------------------------------------------------

/// Peel address arithmetic off `value` and return the object underneath.
///
/// Ports `llvm::getUnderlyingObject`. `max_lookup` bounds the walk;
/// [`MAX_LOOKUP_SEARCH_DEPTH`] is upstream's default and `0` means unbounded,
/// exactly as upstream spells it.
///
/// The result is not guaranteed to be an *identifiable* object — the walk stops
/// at whatever it cannot peel, which may be a `load`, an argument, or `value`
/// itself. [`underlying_objects_for_code_gen`] is the variant that insists
/// on identifiability.
///
/// llvmkit's interned `ptr @g` constant *is* the global it names
/// (`docs/divergences.md` D3), so the walk reads every value it reaches as that
/// global, and that is what it answers with.
pub fn underlying_object<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    max_lookup: u32,
) -> Value<'ctx, B, C> {
    let mut current = global_value_or_self(value);
    let mut count = 0u32;
    while max_lookup == 0 || count < max_lookup {
        count = count.saturating_add(1);
        match peel_one_layer(current) {
            Some(next) => current = global_value_or_self(next),
            None => return current,
        }
    }
    current
}

/// One step of [`underlying_object`]'s loop, or `None` when nothing peels.
fn peel_one_layer<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<Value<'ctx, B, C>> {
    // `dyn_cast<GEPOperator>`: a `getelementptr` instruction or the constant
    // expression of the same name. Only a scalar pointer base peels — a vector
    // of pointers is where the walk stops.
    if let Some(gep) = GepOperator::of(value) {
        return is_pointer(global_value_type(gep.pointer_operand)).then_some(gep.pointer_operand);
    }

    // `Operator::getOpcode(V) == BitCast || AddrSpaceCast`.
    if let Some(opcode) = operator_opcode(value)
        && matches!(opcode, Opcode::BitCast | Opcode::AddrSpaceCast)
        && let Some(source) = operator_operand(value, 0)
    {
        return is_pointer(source.ty()).then_some(source);
    }

    if let ValueKindData::GlobalAlias(alias) = &value.data().kind {
        if global_is_interposable(value.module(), value.slot_trusting_same_module()) {
            return None;
        }
        return Some(value_from_slot(value, alias.aliasee.get()));
    }

    match instruction_kind(value) {
        // A single-argument phi is the shape LCSSA leaves behind.
        Some(InstructionKindData::Phi(data)) => {
            let incoming = data.incoming.borrow();
            let [(operand, _)] = incoming.as_slice() else {
                return None;
            };
            Some(value_from_slot(value, operand.get()))
        }
        // `CaptureTracking` knows capture properties of some intrinsics —
        // `launder.invariant.group` and friends — that attributes cannot
        // express. Going through the shared helper is what keeps the two in
        // sync; disagreeing would let two aliasing pointers be assumed
        // `noalias`.
        Some(
            InstructionKindData::Call(_)
            | InstructionKindData::Invoke(_)
            | InstructionKindData::CallBr(_),
        ) => argument_aliasing_to_returned_pointer_impl(value, false),
        _ => None,
    }
}

/// Try harder than [`underlying_object`] to name a *single* object,
/// following `select` and `phi` when every path agrees.
///
/// Ports `llvm::getUnderlyingObjectAggressive`. When the paths disagree, or
/// more than eight distinct objects turn up, the answer falls back to
/// `underlying_object(value)`.
pub fn underlying_object_aggressive<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Value<'ctx, B, C> {
    let first_object = underlying_object(value, MAX_LOOKUP_SEARCH_DEPTH);
    let mut visited: HashSet<ValueSlot> = HashSet::new();
    let mut worklist = vec![value];
    let mut object: Option<Value<'ctx, B, C>> = None;
    let mut first = true;

    while let Some(candidate) = worklist.pop() {
        let candidate = if first {
            first = false;
            first_object
        } else {
            underlying_object(candidate, MAX_LOOKUP_SEARCH_DEPTH)
        };

        if !visited.insert(candidate.slot_trusting_same_module()) {
            continue;
        }
        if visited.len() == MAX_VISITED_AGGRESSIVE {
            return first_object;
        }

        match instruction_kind(candidate) {
            Some(InstructionKindData::Select(data)) => {
                worklist.push(value_from_slot(candidate, data.true_val.get()));
                worklist.push(value_from_slot(candidate, data.false_val.get()));
                continue;
            }
            Some(InstructionKindData::Phi(data)) => {
                let incoming = data.incoming.borrow();
                worklist.extend(
                    incoming
                        .iter()
                        .map(|(operand, _)| value_from_slot(candidate, operand.get())),
                );
                continue;
            }
            _ => {}
        }

        match object {
            None => object = Some(candidate),
            Some(known)
                if known.slot_trusting_same_module() != candidate.slot_trusting_same_module() =>
            {
                return first_object;
            }
            Some(_) => {}
        }
    }

    object.unwrap_or(first_object)
}

/// Every object `value` may refer to, following `select` and `phi`.
///
/// Ports `llvm::getUnderlyingObjects`. Where
/// [`underlying_object_aggressive`] gives up on disagreement, this collects
/// each answer: given `select %c, ptr %a, ptr %b` it returns both.
pub fn underlying_objects<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    max_lookup: u32,
) -> Vec<Value<'ctx, B, C>> {
    let mut objects = Vec::new();
    let mut visited: HashSet<ValueSlot> = HashSet::new();
    let mut worklist = vec![value];

    while let Some(candidate) = worklist.pop() {
        let candidate = underlying_object(candidate, max_lookup);
        if !visited.insert(candidate.slot_trusting_same_module()) {
            continue;
        }
        match instruction_kind(candidate) {
            Some(InstructionKindData::Select(data)) => {
                worklist.push(value_from_slot(candidate, data.true_val.get()));
                worklist.push(value_from_slot(candidate, data.false_val.get()));
            }
            Some(InstructionKindData::Phi(data)) => {
                // Upstream declines this when `LI` says the phi heads a loop
                // whose object changes each iteration; see the module docs.
                let incoming = data.incoming.borrow();
                worklist.extend(
                    incoming
                        .iter()
                        .map(|(operand, _)| value_from_slot(candidate, operand.get())),
                );
            }
            _ => objects.push(candidate),
        }
    }
    objects
}

/// [`underlying_objects`] plus `inttoptr` chasing, insisting every result
/// is an identifiable object.
///
/// Ports `llvm::getUnderlyingObjectsForCodeGen`. Upstream returns a `bool` and
/// clears its out-parameter on failure; here failure is `None`, so a caller
/// cannot read a half-filled list.
pub fn underlying_objects_for_code_gen<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<Vec<Value<'ctx, B, C>>> {
    let mut objects = Vec::new();
    let mut visited: HashSet<ValueSlot> = HashSet::new();
    let mut working = vec![value];

    while let Some(current) = working.pop() {
        for object in underlying_objects(current, MAX_LOOKUP_SEARCH_DEPTH) {
            if !visited.insert(object.slot_trusting_same_module()) {
                continue;
            }
            if operator_opcode(object) == Some(Opcode::IntToPtr)
                && let Some(operand) = operator_operand(object, 0)
            {
                let base = underlying_object_from_int(operand);
                if is_pointer(base.ty()) {
                    working.push(base);
                    continue;
                }
            }
            // If no identifiable object can be named, this fails too, for
            // safety.
            if !is_identified_object(object) {
                return None;
            }
            objects.push(object);
        }
    }
    Some(objects)
}

/// Express `pointer` as a base plus a constant byte offset.
///
/// Ports `llvm::GetPointerBaseWithConstantOffset`, itself a wrapper around
/// `Value::stripAndAccumulateConstantOffsets` that unpacks the `APInt` into an
/// `int64_t`. Upstream writes the offset through a reference; here it is the
/// second half of the pair, so a base and the offset it belongs to cannot drift
/// apart.
///
/// `allow_non_inbounds` is upstream's parameter: with it clear, only `inbounds`
/// `getelementptr`s peel.
pub fn pointer_base_with_constant_offset<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    pointer: Value<'ctx, B, C>,
    data_layout: &DataLayout,
    allow_non_inbounds: bool,
) -> (Value<'ctx, B, C>, i64) {
    let index_bits = index_type_size_in_bits(global_value_type(pointer), data_layout);
    let (base, offset) = strip_and_accumulate_constant_offsets(
        pointer,
        ApInt::zero(index_bits),
        ConstantOffsetStrip {
            allow_non_inbounds,
            look_through_int_to_ptr: false,
        },
        data_layout,
    );
    (base, offset.try_sext_i64().unwrap_or(0))
}

/// What [`strip_and_accumulate_constant_offsets`] may step through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ConstantOffsetStrip {
    /// `AllowNonInbounds`: a `getelementptr` without `inbounds` peels too.
    pub(crate) allow_non_inbounds: bool,
    /// `LookThroughIntToPtr`: `inttoptr (add (ptrtoint p), off)` peels. Asked
    /// only with [`Self::allow_non_inbounds`], as upstream's arm reads both.
    pub(crate) look_through_int_to_ptr: bool,
}

/// Ports `Value::stripAndAccumulateConstantOffsets` (`llvm/lib/IR/Value.cpp`).
/// `offset` is what upstream takes by reference, and its width is the walk's;
/// the base and the offset it belongs to come back as one pair. A caller whose
/// offset is not at `DataLayout::getIndexTypeSizeInBits(V->getType())` is what
/// upstream asserts on: the two public entries read that width or normalise to
/// it.
///
/// Two parameters have no port because nothing here passes them. `ExternalAnalysis`
/// is the Attributor's, and `AllowInvariantGroup` is the non-constant half of
/// `simplifyLoadInst`, which `InstSimplifyPass` does not have
/// ([`crate::inst_simplify`]).
///
/// As in [`strip_pointer_casts_and_offsets`], every value the walk reaches is
/// read as the global its `ptr @g` constant names (`docs/divergences.md` D3).
pub(crate) fn strip_and_accumulate_constant_offsets<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    offset: ApInt,
    strip: ConstantOffsetStrip,
    data_layout: &DataLayout,
) -> (Value<'ctx, B, C>, ApInt) {
    // `if (!getType()->isPtrOrPtrVectorTy()) return this;`
    if !global_value_type(value).is_ptr_or_ptr_vector() {
        return (value, offset);
    }
    let mut offset = offset;
    let bit_width = offset.bit_width();

    // Even though we don't look through PHI nodes, we could be called on an
    // instruction in an unreachable block, which may be on a cycle.
    let mut current = global_value_or_self(value);
    let mut visited: HashSet<ValueSlot> = HashSet::new();
    visited.insert(current.slot_trusting_same_module());
    loop {
        let next = if let Some(gep) = GepOperator::of(current) {
            // If in-bounds was requested, we do not strip non-in-bounds GEPs.
            if !strip.allow_non_inbounds && !gep.is_in_bounds() {
                return (current, offset);
            }
            // If one of the values we have visited is an addrspacecast, then
            // the pointer type of this GEP may be different from the type of
            // the Ptr parameter which was passed to this function. This means
            // when we construct GEPOffset, we need to use the size of GEP's
            // pointer type rather than the size of the original pointer type.
            let index_bits = index_type_size_in_bits(current.ty(), data_layout);
            let Some(gep_offset) = gep.accumulate_constant_offset(index_bits, data_layout) else {
                return (current, offset);
            };
            // Stop traversal if the pointer offset wouldn't fit in the
            // bit-width provided by the Offset argument. This can happen due
            // to AddrSpaceCast stripping.
            if gep_offset.significant_bits() > bit_width {
                return (current, offset);
            }
            offset = offset.wrapping_add(&gep_offset.sext_or_trunc(bit_width));
            gep.pointer_operand
        } else if matches!(
            operator_opcode(current),
            Some(Opcode::BitCast | Opcode::AddrSpaceCast)
        ) {
            match operator_operand(current, 0) {
                Some(source) => source,
                None => return (current, offset),
            }
        } else if let ValueKindData::GlobalAlias(alias) = &current.data().kind {
            if global_is_interposable(current.module(), current.slot_trusting_same_module()) {
                current
            } else {
                value_from_slot(current, alias.aliasee.get())
            }
        } else if is_call_base(current) {
            returned_arg_operand(current).unwrap_or(current)
        } else if operator_opcode(current).is_some() {
            // Try to accumulate across (inttoptr (add (ptrtoint p), off)).
            let Some((pointer, addend)) = int_to_ptr_of_add(current, bit_width, strip) else {
                return (current, offset);
            };
            offset = offset.wrapping_add(&addend);
            pointer
        } else {
            current
        };
        current = global_value_or_self(next);
        // `while (Visited.insert(V).second);`
        if !visited.insert(current.slot_trusting_same_module()) {
            return (current, offset);
        }
    }
}

/// Constant-only portion of `BasicAAResult::DecomposeGEPExpression`.
pub(crate) struct ConstantGep<B: ModuleBrand> {
    pub(crate) base: ValueId<B>,
    pub(crate) offset: ApInt,
}

/// Peel scalar GEPs and bitcasts in a single address space. A failed
/// decomposition has no offset proof, including when a walk hits its limit.
pub(crate) fn decompose_constant_gep<B: ModuleBrand, C: Capability>(
    value: Value<'_, B, C>,
    address_space: AddressSpace,
    data_layout: &DataLayout,
) -> Option<ConstantGep<B>> {
    let index_bits = data_layout.index_size_in_bits(address_space);
    let mut offset = ApInt::zero(index_bits);
    let mut current = value;
    for _ in 0..MAX_LOOKUP_SEARCH_DEPTH {
        let TypeKind::Pointer { addr_space } = global_value_type(current).kind() else {
            return None;
        };
        if addr_space != address_space {
            return None;
        }
        current = global_value_or_self(current);
        if let Some(gep) = GepOperator::of(current) {
            let displacement = gep.accumulate_constant_offset(index_bits, data_layout)?;
            offset = offset.wrapping_add(&displacement);
            current = gep.pointer_operand;
        } else if operator_opcode(current) == Some(Opcode::BitCast) {
            current = operator_operand(current, 0)?;
        } else {
            if Constant::try_from(current).is_ok_and(is_undef_or_poison) {
                return None;
            }
            return Some(ConstantGep {
                base: current.id(),
                offset,
            });
        }
    }
    None
}

/// `p` and `off` of `value`, when it is `inttoptr (add (ptrtoint p), off)` and
/// the walk may look through it: the `Int2Ptr` arm of
/// [`strip_and_accumulate_constant_offsets`].
fn int_to_ptr_of_add<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    bit_width: u32,
    strip: ConstantOffsetStrip,
) -> Option<(Value<'ctx, B, C>, ApInt)> {
    if !strip.allow_non_inbounds
        || !strip.look_through_int_to_ptr
        || operator_opcode(value) != Some(Opcode::IntToPtr)
    {
        return None;
    }
    let add = operator_operand(value, 0)?;
    if add.ty().scalar_size_in_bits() != bit_width || operator_opcode(add) != Some(Opcode::Add) {
        return None;
    }
    let ptr_to_int = operator_operand(add, 0)?;
    if operator_opcode(ptr_to_int) != Some(Opcode::PtrToInt) {
        return None;
    }
    let addend = operator_operand(add, 1)?;
    let ValueKindData::Constant(ConstantData::Int(words)) = &addend.data().kind else {
        return None;
    };
    Some((
        operator_operand(ptr_to_int, 0)?,
        ApInt::from_words(bit_width, words),
    ))
}

/// The `alloca` `value` ultimately refers to, when there is exactly one.
///
/// Ports `llvm::findAllocaForValue`. With `offset_zero` set, a `getelementptr`
/// only peels when every index is zero, so the answer names the start of the
/// object rather than somewhere inside it.
///
/// `None` covers both of upstream's failure spellings — no alloca found, and
/// more than one found — because neither hands the caller an alloca.
pub fn find_alloca_for_value<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    offset_zero: bool,
) -> Option<Value<'ctx, B, C>> {
    let mut result: Option<Value<'ctx, B, C>> = None;
    let mut visited: HashSet<ValueSlot> = HashSet::new();
    let mut worklist = Vec::new();
    visited.insert(value.slot_trusting_same_module());
    worklist.push(value);

    while let Some(current) = worklist.pop() {
        let mut pending: Vec<Value<'ctx, B, C>> = Vec::new();
        match instruction_kind(current)? {
            InstructionKindData::Alloca(_) => match result {
                Some(known)
                    if known.slot_trusting_same_module() != current.slot_trusting_same_module() =>
                {
                    return None;
                }
                _ => result = Some(current),
            },
            InstructionKindData::Cast(data) => {
                pending.push(value_from_slot(current, data.src.get()));
            }
            InstructionKindData::Phi(data) => {
                let incoming = data.incoming.borrow();
                pending.extend(
                    incoming
                        .iter()
                        .map(|(operand, _)| value_from_slot(current, operand.get())),
                );
            }
            InstructionKindData::Select(data) => {
                pending.push(value_from_slot(current, data.true_val.get()));
                pending.push(value_from_slot(current, data.false_val.get()));
            }
            InstructionKindData::Gep(data) => {
                if offset_zero && !gep_has_all_zero_indices(current, data) {
                    return None;
                }
                pending.push(value_from_slot(current, data.ptr.get()));
            }
            InstructionKindData::Call(_)
            | InstructionKindData::Invoke(_)
            | InstructionKindData::CallBr(_) => {
                // A call only continues the walk through a `returned` argument;
                // anything else could have produced the pointer from nowhere.
                pending.push(returned_arg_operand(current)?);
            }
            _ => return None,
        }
        for candidate in pending {
            if visited.insert(candidate.slot_trusting_same_module()) {
                worklist.push(candidate);
            }
        }
    }

    result
}

// --------------------------------------------------------------------------
// Use-side predicates
// --------------------------------------------------------------------------

/// Whether every user of `value` is a lifetime marker.
///
/// Ports `llvm::onlyUsedByLifetimeMarkers`.
pub fn only_used_by_lifetime_markers<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> bool {
    only_used_by_markers(
        value,
        AllowedMarkers {
            lifetime: true,
            droppable: false,
        },
    )
}

/// Whether every user of `value` is a lifetime marker or a droppable
/// instruction.
///
/// Ports `llvm::onlyUsedByLifetimeMarkersOrDroppableInsts`. Droppable is
/// `User::isDroppable` (`llvm/lib/IR/User.cpp`): `@llvm.assume`,
/// `@llvm.pseudoprobe` and `@llvm.experimental.noalias.scope.decl`, the
/// intrinsics a transform may delete rather than update.
pub fn only_used_by_lifetime_markers_or_droppable_instructions<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    value: Value<'ctx, B, C>,
) -> bool {
    only_used_by_markers(
        value,
        AllowedMarkers {
            lifetime: true,
            droppable: true,
        },
    )
}

/// Which kinds of user [`only_used_by_markers`] tolerates.
///
/// Spells the two adjacent `bool`s of upstream's
/// `onlyUsedByLifetimeMarkersOrDroppableInstsHelper(V, bool AllowLifetime,
/// bool AllowDroppable)`. Unlike the pairs in `round_to_integral` and
/// `is_known_negation`, these two *are* one concept — both answer "may a user
/// of this kind appear" — so they group into one value with named fields
/// rather than becoming two independent enums. Same shape as
/// `ConstantRange`'s `NoWrapKind`, and the same reason: neither flag can be
/// mistaken for the other at a call site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AllowedMarkers {
    /// `llvm.lifetime.start` / `llvm.lifetime.end`.
    lifetime: bool,
    /// `User::isDroppable` intrinsics.
    droppable: bool,
}

/// Ports the static `onlyUsedByLifetimeMarkersOrDroppableInstsHelper`.
fn only_used_by_markers<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    allowed: AllowedMarkers,
) -> bool {
    let AllowedMarkers {
        lifetime: allow_lifetime,
        droppable: allow_droppable,
    } = allowed;
    value.users().all(|user| {
        let Some(name) = called_intrinsic_name(user.to_erased()) else {
            return false;
        };
        if allow_lifetime && matches!(name, "llvm.lifetime.start" | "llvm.lifetime.end") {
            return true;
        }
        allow_droppable
            && matches!(
                name,
                "llvm.assume" | "llvm.pseudoprobe" | "llvm.experimental.noalias.scope.decl"
            )
    })
}

// --------------------------------------------------------------------------
// Call-return aliasing
// --------------------------------------------------------------------------

/// The call argument aliasing rules treat as the same object as the result.
///
/// Ports `llvm::getArgumentAliasingToReturnedPointer`. As upstream's comment
/// warns, this is an *aliasing* property: it says two values name the same
/// object, not that one may be substituted for the other.
pub fn argument_aliasing_to_returned_pointer<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    call: &InstructionView<'ctx, B, C>,
    must_preserve_nullness: bool,
) -> Option<Value<'ctx, B, C>> {
    argument_aliasing_to_returned_pointer_impl(call.to_erased(), must_preserve_nullness)
}

fn argument_aliasing_to_returned_pointer_impl<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    call: Value<'ctx, B, C>,
    must_preserve_nullness: bool,
) -> Option<Value<'ctx, B, C>> {
    if let Some(returned) = returned_arg_operand(call) {
        return Some(returned);
    }
    if !intrinsic_returns_aliasing_argument(call, must_preserve_nullness) {
        return None;
    }
    call_argument(call, 0)
}

/// Whether the intrinsic `call` invokes returns a pointer aliasing its first
/// argument, capturing it only by returning it.
///
/// Ports `llvm::isIntrinsicReturningPointerAliasingArgumentWithoutCapturing`.
/// These intrinsics are not marked `nocapture` (returning counts as capture)
/// and their arguments are not marked `returned` (that would make them
/// useless), so the property has to be spelled out.
pub fn is_intrinsic_returning_pointer_aliasing_argument_without_capturing<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    call: &InstructionView<'ctx, B, C>,
    must_preserve_nullness: bool,
) -> bool {
    intrinsic_returns_aliasing_argument(call.to_erased(), must_preserve_nullness)
}

fn intrinsic_returns_aliasing_argument<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    call: Value<'ctx, B, C>,
    must_preserve_nullness: bool,
) -> bool {
    let Some(name) = called_intrinsic_name(call) else {
        return false;
    };
    match name {
        "llvm.launder.invariant.group"
        | "llvm.strip.invariant.group"
        | "llvm.aarch64.irg"
        | "llvm.aarch64.tagp"
        // `amdgcn.make.buffer.rsrc` does not alter the address, so it preserves
        // null-ness for escape analysis. It does not necessarily map
        // `ptr addrspace(N) null` to the addrspace(8) null descriptor, which
        // upstream documents out of caution rather than acts on.
        | "llvm.amdgcn.make.buffer.rsrc" => true,
        "llvm.ptrmask" => !must_preserve_nullness,
        // Upstream answers `!isPresplitCoroutine()`: the underlying variable
        // changes with the thread id, and the thread id can change at a
        // coroutine suspend point. llvmkit models no presplit-coroutine flag,
        // so this declines — the conservative direction.
        "llvm.threadlocal.address" => false,
        _ => false,
    }
}

// --------------------------------------------------------------------------
// Reading constant data
// --------------------------------------------------------------------------

/// A window into a constant array: an offset and a length.
///
/// Ports `llvm::ConstantDataArraySlice`. Upstream's `Array` field is a
/// `ConstantDataArray *`, the compact representation LLVM uses for an array of
/// primitive constants; llvmkit has no such specialisation — an array constant
/// is one aggregate constant whichever way its elements were written — so
/// [`Self::array`] is the aggregate constant itself.
///
/// A `None` array is upstream's null pointer: a zeroinitializer, which is a
/// perfectly good initializer that simply does not fit the `ConstantDataArray`
/// interface. [`Self::element`] reads `0` from it, as upstream's `operator[]`
/// does.
#[derive(Branded)]
#[branded(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConstantDataArraySlice<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    array: Option<Value<'ctx, B, C>>,
    offset: u64,
    length: u64,
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> ConstantDataArraySlice<'ctx, B, C> {
    /// The backing array constant, or `None` for a zeroinitializer.
    pub fn array(&self) -> Option<Value<'ctx, B, C>> {
        self.array
    }

    /// Where the slice starts, in elements.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// How many elements the slice covers.
    pub fn len(&self) -> u64 {
        self.length
    }

    /// Whether the slice covers no elements.
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Move the start forward by `delta` elements, shortening the slice.
    ///
    /// Ports `ConstantDataArraySlice::move`, whose `assert(Delta < Length)`
    /// guards a caller precondition; here that precondition is the `None`.
    #[must_use]
    pub fn moved(self, delta: u64) -> Option<Self> {
        if delta >= self.length {
            return None;
        }
        Some(Self {
            array: self.array,
            offset: self.offset + delta,
            length: self.length - delta,
        })
    }

    /// Element `index` of the slice, as an unsigned integer.
    ///
    /// Ports `ConstantDataArraySlice::operator[]`, which reads
    /// `Array->getElementAsInteger(I + Offset)` and answers `0` for a
    /// zeroinitializer. Upstream does not bounds-check; `None` here is an index
    /// past the end, which upstream would read out of range.
    pub fn element(&self, index: u64) -> Option<u64> {
        if index >= self.length {
            return None;
        }
        let Some(array) = self.array else {
            return Some(0);
        };
        let position = usize::try_from(index.checked_add(self.offset)?).ok()?;
        let ValueKindData::Constant(ConstantData::Aggregate(elements)) = &array.data().kind else {
            return None;
        };
        let element = value_from_slot(array, *elements.get(position)?);
        match &element.data().kind {
            ValueKindData::Constant(ConstantData::Int(words)) => {
                Some(words.first().copied().unwrap_or(0))
            }
            // A `zeroinitializer` element inside an aggregate.
            ValueKindData::Constant(ConstantData::PointerNull) => Some(0),
            _ => None,
        }
    }
}

/// Read the constant array `value` points into.
///
/// Ports `llvm::getConstantDataArrayInfo`. `element_size` is in *bits* and must
/// be a multiple of 8 — upstream asserts that; here a size that is not is
/// `None`, so the precondition cannot be violated silently.
///
/// `offset` is upstream's starting element offset, added to whatever the
/// pointer arithmetic contributes.
pub fn constant_data_array_info<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    element_size: u32,
    offset: u64,
    data_layout: &DataLayout,
) -> Option<ConstantDataArraySlice<'ctx, B, C>> {
    if element_size == 0 || !element_size.is_multiple_of(8) {
        return None;
    }
    let element_size_in_bytes = u64::from(element_size / 8);

    // Drill down through the pointer expression, ignoring intervening casts,
    // and identify the object it references.
    let global = underlying_object(value, MAX_LOOKUP_SEARCH_DEPTH);
    let Ok(global_variable) = GlobalVariable::try_from(global) else {
        return None;
    };
    if !global_variable.is_constant() || !global_variable.has_definitive_initializer() {
        return None;
    }
    let initializer = global_variable.initializer()?.as_erased();

    // The offset from the global has to be a constant, and the walk has to land
    // on the global itself.
    let index_bits = index_type_size_in_bits(global_value_type(value), data_layout);
    let (base, byte_offset) = strip_and_accumulate_constant_offsets(
        value,
        ApInt::zero(index_bits),
        ConstantOffsetStrip {
            allow_non_inbounds: true,
            look_through_int_to_ptr: false,
        },
        data_layout,
    );
    if base.slot_trusting_same_module() != global.slot_trusting_same_module() {
        return None;
    }
    let start_index = byte_offset.limited_value(u64::MAX);
    if start_index == u64::MAX {
        // An excessive constant offset.
        return None;
    }
    // The offset is in bytes; convert to elements or give up.
    if !start_index.is_multiple_of(element_size_in_bytes) {
        return None;
    }
    let offset = offset.checked_add(start_index / element_size_in_bytes)?;

    let value_type = global_variable.value_type();

    if is_null_constant(initializer) {
        // `getFixedValue`, which asserts on a scalable global: an invalid one,
        // but it parses, and it has no length to read. An unsized global
        // has none either, where `getTypeStoreSize` asserts `isSized`.
        let size_in_bytes = data_layout
            .type_store_size(crate::derived_types::erase_sized(value_type)?)
            .fixed_value()?;
        let length = size_in_bytes / element_size_in_bytes;
        // An empty slice for an undersized constant, so callers can still fold
        // an otherwise-undefined library call into a well-defined expression.
        return Some(ConstantDataArraySlice {
            array: None,
            offset: 0,
            length: length.saturating_sub(offset),
        });
    }

    // Upstream additionally re-reads an arbitrary initializer as bytes via
    // `ReadByteArrayFromGlobal` when `ElementSize == 8`; see the module docs.
    let (element_type, element_count) = value_type.data().as_array()?;
    let element_type = Type::new(element_type, module_ref(global));
    if element_type.kind() != (TypeKind::Integer { bits: element_size }) {
        return None;
    }
    if !matches!(
        &initializer.data().kind,
        ValueKindData::Constant(ConstantData::Aggregate(_))
    ) {
        return None;
    }
    if offset > element_count {
        return None;
    }
    Some(ConstantDataArraySlice {
        array: Some(initializer),
        offset,
        length: element_count - offset,
    })
}

/// Read the constant C string `value` points to.
///
/// Ports `llvm::getConstantStringInfo`. `trim_at_nul` drops the terminator and
/// everything after it, which is upstream's default.
///
/// Upstream writes a `StringRef` into the caller's buffer and returns a
/// `bool`; here the string is the `Some`. It is a `Vec<u8>` rather than a
/// `String` because the bytes are IR data and need not be UTF-8.
pub fn constant_string_info<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    trim_at_nul: bool,
    data_layout: &DataLayout,
) -> Option<Vec<u8>> {
    let slice = constant_data_array_info(value, 8, 0, data_layout)?;

    let Some(_) = slice.array() else {
        if trim_at_nul {
            // A nul-terminated empty string, even for an empty slice. Every
            // caller requires a string argument and the functions they fold are
            // undefined otherwise, so folding this way beats making the call.
            return Some(Vec::new());
        }
        if slice.len() == 1 {
            return Some(vec![0]);
        }
        // No run of zero bytes to hand back.
        return None;
    };

    let mut bytes = Vec::new();
    for index in 0..slice.len() {
        let byte = u8::try_from(slice.element(index)? & 0xff).ok()?;
        if trim_at_nul && byte == 0 {
            // Trim the terminator and anything after it. An unterminated array
            // yields the whole tail; the caller may know its length another way.
            return Some(bytes);
        }
        bytes.push(byte);
    }
    Some(bytes)
}

/// The length of the constant C string `value` points to, plus one.
///
/// Ports `llvm::GetStringLength`, including its `+1`: the answer counts the
/// terminator, so an empty string is `1`. Upstream returns `0` for "cannot
/// tell"; that is `None` here, so a caller cannot mistake it for a length.
///
/// `char_size` is in bits and defaults to 8 upstream.
pub fn string_length<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    char_size: u32,
    data_layout: &DataLayout,
) -> Option<u64> {
    if !is_pointer(value.ty()) {
        return None;
    }
    let mut phis: HashSet<ValueSlot> = HashSet::new();
    match string_length_recursive(value, &mut phis, char_size, data_layout) {
        // Upstream's `~0ULL` means an infinite phi cycle: dead code, reported
        // as the empty string.
        StringLength::Cyclic => Some(1),
        StringLength::Known(length) => Some(length),
        StringLength::Unknown => None,
    }
}

/// The three answers upstream's `GetStringLengthH` packs into a `uint64_t`:
/// `0` for unknown, `~0ULL` for "already visiting this phi", anything else for
/// a length.
enum StringLength {
    Unknown,
    Cyclic,
    Known(u64),
}

/// Ports the static `GetStringLengthH`.
fn string_length_recursive<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    phis: &mut HashSet<ValueSlot>,
    char_size: u32,
    data_layout: &DataLayout,
) -> StringLength {
    // Look through no-op pointer casts.
    let value = strip_pointer_casts(value);

    if let Some(InstructionKindData::Phi(data)) = instruction_kind(value) {
        if !phis.insert(value.slot_trusting_same_module()) {
            return StringLength::Cyclic;
        }
        // See whether every incoming string has the same length.
        let incoming: Vec<ValueSlot> = data
            .incoming
            .borrow()
            .iter()
            .map(|(operand, _)| operand.get())
            .collect();
        let mut so_far: Option<u64> = None;
        for operand in incoming {
            match string_length_recursive(
                value_from_slot(value, operand),
                phis,
                char_size,
                data_layout,
            ) {
                StringLength::Unknown => return StringLength::Unknown,
                StringLength::Cyclic => continue,
                StringLength::Known(length) => match so_far {
                    Some(known) if known != length => return StringLength::Unknown,
                    _ => so_far = Some(length),
                },
            }
        }
        return match so_far {
            Some(length) => StringLength::Known(length),
            None => StringLength::Cyclic,
        };
    }

    // `strlen(select(c, x, y))` is a length only when both arms agree.
    if let Some(InstructionKindData::Select(data)) = instruction_kind(value) {
        let true_value = value_from_slot(value, data.true_val.get());
        let false_value = value_from_slot(value, data.false_val.get());
        let first = string_length_recursive(true_value, phis, char_size, data_layout);
        if matches!(first, StringLength::Unknown) {
            return StringLength::Unknown;
        }
        let second = string_length_recursive(false_value, phis, char_size, data_layout);
        return match (first, second) {
            (_, StringLength::Unknown) => StringLength::Unknown,
            (StringLength::Cyclic, other) => other,
            (other, StringLength::Cyclic) => other,
            (StringLength::Known(a), StringLength::Known(b)) if a == b => StringLength::Known(a),
            _ => StringLength::Unknown,
        };
    }

    // Otherwise, try to read the string.
    let Some(slice) = constant_data_array_info(value, char_size, 0, data_layout) else {
        return StringLength::Unknown;
    };
    if slice.array().is_none() {
        // A zeroinitializer, including an empty one.
        return StringLength::Known(1);
    }
    // Find the first nul. A conservative answer even without one is safe: the
    // string function being folded is otherwise undefined, and folding beats
    // making the undefined call.
    let mut null_index = 0u64;
    while null_index < slice.len() {
        if slice.element(null_index) == Some(0) {
            break;
        }
        null_index += 1;
    }
    StringLength::Known(null_index + 1)
}

/// The `i8` value `value` is made of, when it can be built by repeating one
/// byte in memory.
///
/// Ports `llvm::isBytewiseValue`. True of every `i8` obviously, but also of
/// `i32 0`, `i32 -1`, `i16 0xF0F0` and `double 0.0`; `i16 0x1234` is `None`.
///
/// Upstream returns a `Value *` — either the original `i8`, or a freshly minted
/// `i8` constant, or the `i8 undef` that means "entirely undef and padding".
/// Building a constant is a module mutation, so this returns the *byte* instead
/// and spells undef as [`BytewiseValue::AnyByte`]. The one case upstream can
/// return a non-constant, an `i8`-typed value, is [`BytewiseValue::Value`].
pub fn is_bytewise_value<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    data_layout: &DataLayout,
) -> Option<BytewiseValue<'ctx, B, C>> {
    // Undef does not care which byte.
    //
    // Ordered before the `i8` arm, where upstream orders it after. Upstream can
    // afford the other order because LLVM uniques constants: its first arm
    // hands back `V`, and for an `i8 undef` that `V` *is* the `UndefInt8`
    // sentinel every later `Merge` compares against by pointer. llvmkit has no
    // such identity, so the sentinel is named up front instead. The two agree
    // on every answer, including the printed one — `AnyByte` is what upstream's
    // `UndefValue::get(i8)` prints as.
    if matches!(
        &value.data().kind,
        ValueKindData::Constant(ConstantData::Undef)
    ) {
        return Some(BytewiseValue::AnyByte);
    }

    // All byte-wide stores are splatable, even of an arbitrary variable.
    if value.ty().kind() == (TypeKind::Integer { bits: 8 }) {
        return Some(BytewiseValue::Value(value));
    }

    // Poison for a zero-sized type. An unsized type has no bytes to answer
    // with, where upstream's `getTypeStoreSize` asserts `isSized`.
    let value_ty = crate::derived_types::erase_sized(value.ty())?;
    if data_layout.type_store_size(value_ty).known_min_value() == 0 {
        return Some(BytewiseValue::AnyByte);
    }

    let ValueKindData::Constant(constant) = &value.data().kind else {
        // A non-constant could in principle be recognised —
        //   %a = zext i8 %X to i16 / %b = shl i16 %a, 8 / %c = or i16 %a, %b
        // — but upstream does not bother without a motivating case, and neither
        // does this.
        return None;
    };

    // `null`, `zeroinitializer` and friends.
    if is_null_constant(value) {
        return Some(BytewiseValue::Byte(0));
    }

    match constant {
        // A float is byteable exactly when its bit pattern is.
        ConstantData::Float(bits) => {
            let width = float_bit_width(value.ty())?;
            // Upstream declines the long-double formats, whose constraints are
            // strange; those are the widths `float_bit_width` returns `None`
            // for.
            splat_byte(&ApInt::from_words(width, &to_words(*bits))).map(BytewiseValue::Byte)
        }
        // Any integer whose width is a multiple of 8 and whose bytes agree.
        ConstantData::Int(words) => {
            let TypeKind::Integer { bits } = value.ty().kind() else {
                return None;
            };
            if !bits.is_multiple_of(8) {
                return None;
            }
            splat_byte(&ApInt::from_words(bits, words)).map(BytewiseValue::Byte)
        }
        // A scalable splat is upstream's `shufflevector` `ConstantExpr`, which
        // only the `IntToPtr` arm admits: "Don't try to handle the handful of
        // other constants."
        ConstantData::Splat { .. } if value.ty().kind() == TypeKind::ScalableVector => None,
        // Every element has to agree, with undef matching anything. A fixed
        // splat's lanes are all its element, so merging it once is merging
        // them all.
        ConstantData::Aggregate(_) | ConstantData::Splat { .. } => {
            let mut merged = BytewiseValue::AnyByte;
            for element in constant.lane_slots().into_iter().flatten() {
                let element = value_from_slot(value, *element);
                merged = merge_bytewise(merged, is_bytewise_value(element, data_layout)?)?;
            }
            Some(merged)
        }
        _ => None,
    }
}

/// What [`is_bytewise_value`] found.
///
/// A [`Value`](Self::Value) answer carries the capability of the value asked
/// about.
#[derive(Branded)]
#[branded(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BytewiseValue<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    /// A concrete byte. Upstream mints `ConstantInt::get(i8, byte)`.
    Byte(u8),
    /// Every byte is undef or padding, so any byte will do. Upstream's
    /// `UndefValue::get(i8)`.
    AnyByte,
    /// An `i8`-typed value that is not a constant — upstream returns `V` itself
    /// from the first arm.
    Value(Value<'ctx, B, C>),
}

/// Ports the `Merge` lambda inside `isBytewiseValue`.
fn merge_bytewise<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: BytewiseValue<'ctx, B, C>,
    rhs: BytewiseValue<'ctx, B, C>,
) -> Option<BytewiseValue<'ctx, B, C>> {
    match (lhs, rhs) {
        (BytewiseValue::AnyByte, other) | (other, BytewiseValue::AnyByte) => Some(other),
        (BytewiseValue::Byte(a), BytewiseValue::Byte(b)) if a == b => Some(BytewiseValue::Byte(a)),
        (BytewiseValue::Value(a), BytewiseValue::Value(b))
            if a.slot_trusting_same_module() == b.slot_trusting_same_module() =>
        {
            Some(BytewiseValue::Value(a))
        }
        _ => None,
    }
}

/// The scalar already sitting in `value` at `indices`, if one is.
///
/// Ports `llvm::FindInsertedValue` at its default `InsertBefore = nullopt`:
/// given `insertvalue`/`extractvalue` chains and constant aggregates, follow
/// the indices to whatever register already holds that element. `None` when the
/// element is not separately available — a `load` of a struct, say, or a
/// function's aggregate return.
///
/// Upstream's `InsertBefore` variant additionally *builds* `insertvalue`
/// instructions to reassemble a sub-aggregate; see the module docs for why that
/// half is absent.
pub fn find_inserted_value<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    indices: &[u32],
) -> Option<Value<'ctx, B, C>> {
    // Nothing to index? The value itself — useful at the end of the recursion.
    let Some((&first, rest)) = indices.split_first() else {
        return Some(value);
    };

    if let ValueKindData::Constant(_) = &value.data().kind {
        // `C->getAggregateElement(idx)`.
        let element = Constant::from_parts(value).aggregate_element(first)?;
        return find_inserted_value(element.as_erased(), rest);
    }

    match instruction_kind(value)? {
        InstructionKindData::InsertValue(data) => {
            // Walk the insertvalue's indices alongside the requested ones.
            for (position, own) in data.indices.iter().enumerate() {
                let Some(requested) = indices.get(position) else {
                    // The request names part of a nested aggregate. Rebuilding
                    // it needs new `insertvalue`s, which this does not do.
                    return None;
                };
                if requested != own {
                    // This insertvalue writes somewhere else; look in the
                    // aggregate it wrote into.
                    return find_inserted_value(
                        value_from_slot(value, data.aggregate.get()),
                        indices,
                    );
                }
            }
            // The indices match, possibly only partially; continue into the
            // inserted value with whatever is left.
            find_inserted_value(
                value_from_slot(value, data.value.get()),
                indices.get(data.indices.len()..).unwrap_or(&[]),
            )
        }
        InstructionKindData::ExtractValue(data) => {
            // Extracting from something extracted: go to the original and chain
            // the index lists.
            let mut chained = data.indices.to_vec();
            chained.extend_from_slice(indices);
            find_inserted_value(value_from_slot(value, data.aggregate.get()), &chained)
        }
        // Otherwise unknown — extracting from a call result or a load.
        _ => None,
    }
}

// --------------------------------------------------------------------------
// Shared helpers
// --------------------------------------------------------------------------

/// Ports the static `getUnderlyingObjectFromInt`: walk back through integer
/// arithmetic to the `ptrtoint` that started it.
fn underlying_object_from_int<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Value<'ctx, B, C> {
    let mut current = value;
    loop {
        let Some(opcode) = operator_opcode(current) else {
            return current;
        };
        // A `ptrtoint` hands control back to the pointer walk.
        if opcode == Opcode::PtrToInt {
            return operator_operand(current, 0).unwrap_or(current);
        }
        // An `add` of a constant, a multiply or a phi is likely to lead to the
        // base object on its left. The multiply cannot itself be computing the
        // address, because callers only care when the result is identifiable.
        if opcode != Opcode::Add {
            return current;
        }
        let (Some(lhs), Some(rhs)) = (operator_operand(current, 0), operator_operand(current, 1))
        else {
            return current;
        };
        let rhs_leads_to_base = matches!(
            &rhs.data().kind,
            ValueKindData::Constant(ConstantData::Int(_))
        ) || operator_opcode(rhs) == Some(Opcode::Mul)
            || matches!(instruction_kind(rhs), Some(InstructionKindData::Phi(_)));
        if !rhs_leads_to_base {
            return current;
        }
        current = lhs;
    }
}

/// Which instantiation of `stripPointerCastsAndOffsets` a walk is: upstream's
/// `PointerStripKind` (`llvm/lib/IR/Value.cpp`) for the implemented queries.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PointerStripKind {
    /// `PSK_ZeroIndices` — [`strip_pointer_casts`].
    ZeroIndices,
    /// `PSK_ZeroIndicesAndAliases` — [`strip_pointer_casts_and_aliases`].
    ZeroIndicesAndAliases,
    /// `PSK_ZeroIndicesSameRepresentation` —
    /// [`strip_pointer_casts_same_representation`].
    ZeroIndicesSameRepresentation,
    /// `PSK_ForAliasAnalysis` — [`strip_pointer_casts_for_alias_analysis`].
    ForAliasAnalysis,
    /// `PSK_InBounds` — [`strip_in_bounds_offsets`].
    InBounds,
}

/// Ports the static `stripPointerCastsAndOffsets` (`llvm/lib/IR/Value.cpp`),
/// the one walk behind [`strip_pointer_casts`],
/// [`strip_pointer_casts_and_aliases`],
/// [`strip_pointer_casts_same_representation`] and
/// [`strip_in_bounds_offsets`], in that template's arm order: a
/// `GEPOperator` ([`GepOperator`]), `bitcast` of a pointer, `addrspacecast`
/// (not for `ZeroIndicesSameRepresentation`), a `GlobalAlias`'s aliasee (for
/// `ZeroIndicesAndAliases` only), a single-incoming PHI for AA, and a call's
/// `returned` argument. AA also strips `launder` / `strip.invariant.group`.
///
/// One spelling difference, house doctrine rather than a divergence: llvmkit's
/// interned `ptr @g` constant (`ConstantData::GlobalValueRef`) *is* upstream's
/// `GlobalValue` (`docs/divergences.md` D3), so every value the walk reaches —
/// the input, each step, and so the answer — is read as the global it names.
fn strip_pointer_casts_and_offsets<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    kind: PointerStripKind,
) -> Value<'ctx, B, C> {
    // `if (!V->getType()->isPointerTy()) return V;` — `isPointerTy` is the
    // opaque `PointerTyID` only; a `TypedPointerType` is not one.
    if !is_opaque_pointer(value.ty()) {
        return value;
    }
    let mut current = global_value_or_self(value);
    // `SmallPtrSet<const Value *, 4> Visited; Visited.insert(V);` — the
    // value may sit on a cycle in an unreachable block.
    let mut visited: HashSet<ValueSlot> = HashSet::new();
    visited.insert(current.slot_trusting_same_module());
    loop {
        let next = if let Some(gep) = GepOperator::of(current) {
            // `if (auto *GEP = dyn_cast<GEPOperator>(V)) { switch (StripKind) {
            //    case PSK_ZeroIndices: … if (!GEP->hasAllZeroIndices()) return V;
            //    break; … case PSK_InBounds: if (!GEP->isInBounds()) return V;
            //    break; } V = GEP->getPointerOperand(); }`
            let strips = match kind {
                PointerStripKind::ZeroIndices
                | PointerStripKind::ZeroIndicesAndAliases
                | PointerStripKind::ZeroIndicesSameRepresentation
                | PointerStripKind::ForAliasAnalysis => gep.has_all_zero_indices(),
                PointerStripKind::InBounds => gep.is_in_bounds(),
            };
            if !strips {
                return current;
            }
            gep.pointer_operand
        } else {
            match operator_opcode(current) {
                // `else if (Operator::getOpcode(V) == Instruction::BitCast) {
                //    Value *NewV = cast<Operator>(V)->getOperand(0);
                //    if (!NewV->getType()->isPointerTy()) return V; V = NewV; }`
                Some(Opcode::BitCast) => match operator_operand(current, 0) {
                    Some(next) if is_opaque_pointer(next.ty()) => next,
                    _ => return current,
                },
                // `else if (StripKind != PSK_ZeroIndicesSameRepresentation &&
                //    Operator::getOpcode(V) == Instruction::AddrSpaceCast)
                //    V = cast<Operator>(V)->getOperand(0);`
                Some(Opcode::AddrSpaceCast)
                    if kind != PointerStripKind::ZeroIndicesSameRepresentation =>
                {
                    match operator_operand(current, 0) {
                        Some(next) => next,
                        None => return current,
                    }
                }
                _ => match &current.data().kind {
                    // `else if (StripKind == PSK_ZeroIndicesAndAliases &&
                    //    isa<GlobalAlias>(V)) V = cast<GlobalAlias>(V)->getAliasee();`
                    ValueKindData::GlobalAlias(alias)
                        if kind == PointerStripKind::ZeroIndicesAndAliases =>
                    {
                        value_from_slot(current, alias.aliasee.get())
                    }
                    // `else { if (const auto *Call = dyn_cast<CallBase>(V)) { if
                    //    (const Value *RV = Call->getReturnedArgOperand()) { V =
                    //    RV; continue; } … } return V; }`
                    ValueKindData::Instruction(instruction)
                        if kind == PointerStripKind::ForAliasAnalysis
                            && let InstructionKindData::Phi(phi) = &instruction.kind
                            && let [(operand, _)] = phi.incoming.borrow().as_slice() =>
                    {
                        value_from_slot(current, operand.get())
                    }
                    _ => {
                        // CallBase::getReturnedArgOperand takes precedence over
                        // either invariant-group intrinsic.
                        if let Some(returned) = returned_arg_operand(current) {
                            returned
                        } else if kind == PointerStripKind::ForAliasAnalysis
                            && matches!(
                                called_intrinsic_name(current),
                                Some("llvm.launder.invariant.group" | "llvm.strip.invariant.group")
                            )
                            && let Some(argument) = call_argument(current, 0)
                        {
                            argument
                        } else {
                            return current;
                        }
                    }
                },
            }
        };
        current = global_value_or_self(next);
        // `while (Visited.insert(V).second);`
        if !visited.insert(current.slot_trusting_same_module()) {
            return current;
        }
    }
}

/// Ports `Value::stripPointerCastsForAliasAnalysis` via the shared pointer walk.
pub(crate) fn strip_pointer_casts_for_alias_analysis<B: ModuleBrand, C: Capability>(
    value: Value<'_, B, C>,
) -> Value<'_, B, C> {
    strip_pointer_casts_and_offsets(value, PointerStripKind::ForAliasAnalysis)
}

/// Ports `Value::stripPointerCasts` (`llvm/lib/IR/Value.cpp`) — the
/// `PSK_ZeroIndices` instantiation of [`strip_pointer_casts_and_offsets`].
///
/// Its callers here: `GetStringLengthH`'s strip
/// ([`string_length`]), `classifyEHPersonality`
/// ([`crate::eh_personalities::classify_eh_personality`]) and
/// `Verifier::visitEHPadPredecessors`'s invoke-callee test.
pub(crate) fn strip_pointer_casts<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Value<'ctx, B, C> {
    strip_pointer_casts_and_offsets(value, PointerStripKind::ZeroIndices)
}

/// Ports `Value::stripInBoundsOffsets` (`llvm/lib/IR/Value.cpp`) — the
/// `PSK_InBounds` instantiation of [`strip_pointer_casts_and_offsets`], whose
/// GEP arm peels an `inbounds` GEP whatever its indices are.
///
/// `Verifier::visitCallBase`'s `swifterror` loop is its one caller here:
/// `dyn_cast<AllocaInst>(SwiftErrorArg->stripInBoundsOffsets())`.
pub(crate) fn strip_in_bounds_offsets<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Value<'ctx, B, C> {
    strip_pointer_casts_and_offsets(value, PointerStripKind::InBounds)
}

/// Ports `Value::stripPointerCastsAndAliases` (`llvm/lib/IR/Value.cpp`) — the
/// `PSK_ZeroIndicesAndAliases` instantiation of
/// [`strip_pointer_casts_and_offsets`].
///
/// `GlobalIFunc::getResolverFunction` is its one caller upstream that llvmkit
/// ports (`Verifier::visitGlobalIFunc`).
///
/// What that caller reaches, since it hands in an ifunc's resolver — a
/// constant (`GlobalIfunc::set_resolver` and `GlobalIfuncBuilder` take an
/// `IsConstant`) — and every step goes to a constant's operand or an alias's
/// aliasee, itself a constant:
/// - both `getelementptr` exits, on both forms of constant GEP. A zero-index
///   constant expression survives folding when it carries `inrange`, as
///   `ConstantFoldGetElementPtr`'s `IsNoOp` spares it upstream — locked, zero
///   and non-zero, by
///   `parser_module_level.rs::an_ifunc_resolver_is_stripped_through_a_zero_index_getelementptr`.
///   llvmkit's compact `GepOffset` form survives at offset 0 when
///   `FunctionValue::as_aggregate_ptr`, or `GlobalVariable::as_global_constant_ptr_offset`
///   / `ptr_offset` given 0, interns it without folding — the fourth
///   `intern_constant_gep_offset` caller, `constant_folding::build_canonical_i8_gep`,
///   returns the base for a zero offset (`rg -n "intern_constant_gep_offset\("
///   crates/llvmkit-ir/src` lists those four calls and the definition) —
///   locked, zero and non-zero, by
///   `globals_basic.rs::an_ifunc_resolver_is_stripped_through_a_compact_zero_offset_getelementptr`;
/// - the `bitcast` arm only through a non-pointer operand (`bitcast (<1 x ptr>
///   … to ptr)`, pinned by
///   `parser_module_level.rs::an_ifunc_resolver_behind_a_vector_bitcast_is_no_function`),
///   whose exit and a continue land equally on no `Function`, so no test
///   through this caller can tell them apart. A `ptr`-to-`ptr` constant
///   bitcast — the continue exit — is folded to its operand before it can be
///   a resolver (`FoldBitCast`'s `SrcTy == DestTy`, llvmkit's
///   `constant_fold::fold_bitcast`);
/// - never an instruction, so neither the `CallBase` returned-argument arm nor
///   an instruction GEP: [`returned_arg_operand`] answers only for a `call`,
///   `invoke` or `callbr` instruction. Both are ported for a caller that hands
///   in an instruction.
pub(crate) fn strip_pointer_casts_and_aliases<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Value<'ctx, B, C> {
    strip_pointer_casts_and_offsets(value, PointerStripKind::ZeroIndicesAndAliases)
}

/// The global an interned `ptr @g` constant names, or `value` itself — the
/// D3 reading [`strip_pointer_casts_and_offsets`] applies at every step.
pub(crate) fn global_value_or_self<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Value<'ctx, B, C> {
    match &value.data().kind {
        ValueKindData::Constant(ConstantData::GlobalValueRef { value: global }) => {
            value_from_slot(value, *global)
        }
        _ => value,
    }
}

/// `isPointerTy`: the opaque `PointerTyID` only, not a `TypedPointerType`
/// (which [`is_pointer`] also admits).
fn is_opaque_pointer<'ctx, B: ModuleBrand + 'ctx, C: Capability>(ty: Type<'ctx, B, C>) -> bool {
    matches!(ty.kind(), TypeKind::Pointer { .. })
}

/// A `GEPOperator` (`llvm/include/llvm/IR/Operator.h`): a `getelementptr`
/// instruction, a `getelementptr` constant expression, or llvmkit's compact
/// `getelementptr inbounds (i8, ptr @g, i64 off)` (`ConstantData::GepOffset`),
/// which stands for the constant expression of that spelling.
pub(crate) struct GepOperator<'ctx, B: ModuleBrand, C: Capability> {
    /// `GEPOperator::getPointerOperand`.
    pub(crate) pointer_operand: Value<'ctx, B, C>,
    form: GepForm<'ctx>,
}

/// Where a [`GepOperator`]'s indices and flags live.
enum GepForm<'ctx> {
    Instruction(&'ctx GepInstData),
    Expr(&'ctx ConstantExprData),
    /// The compact form: its one index is `offset`, and it is always
    /// `inbounds`.
    Compact {
        offset: i64,
    },
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> GepOperator<'ctx, B, C> {
    /// `dyn_cast<GEPOperator>(V)`.
    pub(crate) fn of(value: Value<'ctx, B, C>) -> Option<Self> {
        if let Some(InstructionKindData::Gep(data)) = instruction_kind(value) {
            return Some(Self {
                pointer_operand: value_from_slot(value, data.ptr.get()),
                form: GepForm::Instruction(data),
            });
        }
        match &value.data().kind {
            ValueKindData::Constant(ConstantData::Expr(expr))
                if expr.opcode == ConstantExprOpcode::GetElementPtr =>
            {
                Some(Self {
                    pointer_operand: value_from_slot(value, *expr.operands.first()?),
                    form: GepForm::Expr(expr),
                })
            }
            ValueKindData::Constant(ConstantData::GepOffset { base_id, off }) => Some(Self {
                pointer_operand: value_from_slot(value, *base_id),
                form: GepForm::Compact { offset: *off },
            }),
            _ => None,
        }
    }

    /// `GEPOperator::hasAllZeroIndices`: every index a zero `ConstantInt`.
    fn has_all_zero_indices(&self) -> bool {
        match &self.form {
            GepForm::Instruction(data) => gep_has_all_zero_indices(self.pointer_operand, data),
            GepForm::Expr(expr) => {
                expr.operands.iter().skip(1).all(|index| {
                    is_zero_constant_int(value_from_slot(self.pointer_operand, *index))
                })
            }
            GepForm::Compact { offset } => *offset == 0,
        }
    }

    /// `GEPOperator::isInBounds`.
    fn is_in_bounds(&self) -> bool {
        match &self.form {
            GepForm::Instruction(data) => data.flags.contains(GepNoWrapFlags::IN_BOUNDS),
            GepForm::Expr(expr) => matches!(
                &expr.flags,
                ConstantExprFlags::Gep(gep) if gep.no_wrap().contains(GepNoWrapFlags::IN_BOUNDS)
            ),
            GepForm::Compact { .. } => true,
        }
    }

    /// `GEP->getOperand(1)`, when `GEP->getNumIndices() == 1` and
    /// `GEP->getSourceElementType()->isIntegerTy(8)`, for a constant expression.
    /// The compact form has no slot for its index, which is a `ConstantInt`.
    pub(crate) fn sole_index_of_byte_gep_expr(&self) -> Option<ValueSlot> {
        let GepForm::Expr(expr) = &self.form else {
            return None;
        };
        let [_, index] = expr.operands.as_ref() else {
            return None;
        };
        let source_ty = Type::new(expr.source_ty?, module_ref(self.pointer_operand));
        matches!(source_ty.kind(), TypeKind::Integer { bits: 8 }).then_some(*index)
    }

    /// `GEPOperator::accumulateConstantOffset`, onto a zero of `index_bits`.
    /// `None` is upstream's `false`.
    pub(crate) fn accumulate_constant_offset(
        &self,
        index_bits: u32,
        data_layout: &DataLayout,
    ) -> Option<ApInt> {
        match &self.form {
            GepForm::Instruction(data) => {
                gep_constant_offset(self.pointer_operand, data, index_bits, data_layout)
            }
            GepForm::Expr(expr) => {
                let source_ty = Type::new(expr.source_ty?, module_ref(self.pointer_operand));
                let (_, indices) = expr.operands.split_first()?;
                accumulate_constant_offset(source_ty, indices, index_bits, data_layout)
            }
            GepForm::Compact { offset } => Some(signed_ap_int(*offset, index_bits)),
        }
    }
}

/// `isa<ConstantInt>(V) && cast<ConstantInt>(V)->isZero()`.
fn is_zero_constant_int<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> bool {
    matches!(
        &value.data().kind,
        ValueKindData::Constant(ConstantData::Int(words)) if words.iter().all(|word| *word == 0)
    )
}

/// Ports `Value::stripPointerCastsSameRepresentation` (`llvm/lib/IR/Value.cpp`)
/// — the `PSK_ZeroIndicesSameRepresentation` instantiation of
/// [`strip_pointer_casts_and_offsets`], used by
/// `isGuaranteedNotToBeUndefOrPoison` before its allocated-object test.
///
/// Its one difference from [`strip_pointer_casts`] is `addrspacecast`, which
/// this never peels: the template's arm is guarded by `StripKind !=
/// PSK_ZeroIndicesSameRepresentation`, with a `TODO` to look through a cast
/// known not to change the representation. (The comment above the call in
/// `isGuaranteedNotToBeUndefOrPoison` says the strip "can strip off
/// addrspacecast that do not change bit representation"; the routine it calls
/// does not, and the routine is what is ported.)
///
/// Crate-visible rather than public: `Value.h` is not a surface the
/// ValueTracking parity ledger tracks.
pub(crate) fn strip_pointer_casts_same_representation<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    value: Value<'ctx, B, C>,
) -> Value<'ctx, B, C> {
    strip_pointer_casts_and_offsets(value, PointerStripKind::ZeroIndicesSameRepresentation)
}

/// Ports `llvm::isIdentifiedObject` (`llvm/lib/Analysis/AliasAnalysis.cpp`).
pub(crate) fn is_identified_object<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> bool {
    matches!(
        &value.data().kind,
        // A `GlobalAlias` is deliberately excluded: it names another object.
        ValueKindData::GlobalVariable(_)
            | ValueKindData::Function(_)
            | ValueKindData::GlobalIfunc(_)
    ) || is_identified_function_local(value)
}

/// Ports `llvm::isIdentifiedFunctionLocal` (`llvm/lib/Analysis/AliasAnalysis.cpp`).
pub(crate) fn is_identified_function_local<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> bool {
    match &value.data().kind {
        // `isNoAliasOrByValArgument`.
        ValueKindData::Argument { parent_fn, slot } => {
            if !is_pointer(value.ty()) {
                return false;
            }
            let function = value_from_slot(value, *parent_fn);
            let ValueKindData::Function(data) = &function.data().kind else {
                return false;
            };
            let attributes = data.attributes.borrow();
            let index = AttrIndex::Param(*slot);
            attributes.has_kind(index, AttrKind::NoAlias)
                || attributes.has_kind(index, AttrKind::ByVal)
        }
        ValueKindData::Instruction(instruction) => {
            matches!(&instruction.kind, InstructionKindData::Alloca(_))
                // `isNoAliasCall` reads the call site and the called function.
                || CallBaseParts::of(value.module.context(), &instruction.kind)
                    .is_some_and(|call| call.has_return_attribute(value.module, AttrKind::NoAlias))
        }
        _ => false,
    }
}

/// Ports BasicAA's `isArgumentOrArgumentLike`: a parameter or an
/// `extractvalue` of a parameter.
pub(crate) fn is_argument_or_argument_like<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> bool {
    if matches!(&value.data().kind, ValueKindData::Argument { .. }) {
        return true;
    }
    if let Some(InstructionKindData::ExtractValue(extract)) = instruction_kind(value) {
        return matches!(
            &value_from_slot(value, extract.aggregate.get()).data().kind,
            ValueKindData::Argument { .. }
        );
    }
    false
}

/// Ports `Constant::isNullValue` for the constant forms llvmkit stores.
fn is_null_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(value: Value<'ctx, B, C>) -> bool {
    matches!(&value.data().kind, ValueKindData::Constant(_))
        && Constant::from_parts(value).is_null_value()
}

/// The one byte `bits` repeats, when every byte is the same.
/// Ports the `CI->getValue().isSplat(8)` test plus the `trunc(8)` that follows.
fn splat_byte(bits: &ApInt) -> Option<u8> {
    let width = bits.bit_width();
    if width == 0 || !width.is_multiple_of(8) {
        return None;
    }
    let first = u8::try_from(bits.extract_bits(8, 0).limited_value(u64::from(u8::MAX))).ok()?;
    let mut position = 8;
    while position < width {
        let byte = u8::try_from(
            bits.extract_bits(8, position)
                .limited_value(u64::from(u8::MAX)),
        )
        .ok()?;
        if byte != first {
            return None;
        }
        position += 8;
    }
    Some(first)
}

/// The integer width `isBytewiseValue` reinterprets a float at, or `None` for
/// the long-double formats upstream declines.
fn float_bit_width<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
) -> Option<u32> {
    match ty.kind() {
        TypeKind::Half | TypeKind::Bfloat => Some(16),
        TypeKind::Float => Some(32),
        TypeKind::Double => Some(64),
        _ => None,
    }
}

fn to_words(bits: u128) -> [u64; 2] {
    [
        u64::try_from(bits & u128::from(u64::MAX)).unwrap_or(0),
        u64::try_from(bits >> 64).unwrap_or(0),
    ]
}

/// Ports `Operator::getOpcode`: the opcode of an instruction *or* of a constant
/// expression, which upstream reaches through the same `Operator` base.
///
/// llvmkit's compact `getelementptr inbounds (i8, ptr @g, i64 off)`
/// (`ConstantData::GepOffset`) is a `GEPOperator` upstream, so it answers
/// `GetElementPtr`. [`operator_operand`] cannot hand out its offset, which is
/// no arena value; [`GepOperator`] reads the pointer operand, indices and
/// flags of all three forms.
fn operator_opcode<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<Opcode> {
    match &value.data().kind {
        ValueKindData::Instruction(instruction) => Some(instruction.kind.opcode()),
        ValueKindData::Constant(ConstantData::GepOffset { .. }) => Some(Opcode::GetElementPtr),
        ValueKindData::Constant(ConstantData::Expr(expr)) => Some(match expr.opcode {
            ConstantExprOpcode::Add => Opcode::Add,
            ConstantExprOpcode::Sub => Opcode::Sub,
            ConstantExprOpcode::Xor => Opcode::Xor,
            ConstantExprOpcode::GetElementPtr => Opcode::GetElementPtr,
            ConstantExprOpcode::ShuffleVector => Opcode::ShuffleVector,
            ConstantExprOpcode::InsertElement => Opcode::InsertElement,
            ConstantExprOpcode::ExtractElement => Opcode::ExtractElement,
            ConstantExprOpcode::Trunc => Opcode::Trunc,
            ConstantExprOpcode::PtrToAddr => Opcode::PtrToAddr,
            ConstantExprOpcode::PtrToInt => Opcode::PtrToInt,
            ConstantExprOpcode::IntToPtr => Opcode::IntToPtr,
            ConstantExprOpcode::BitCast => Opcode::BitCast,
            ConstantExprOpcode::AddrSpaceCast => Opcode::AddrSpaceCast,
        }),
        _ => None,
    }
}

/// Operand `index` of an instruction or constant expression, in the order
/// `User::operands` yields them.
fn operator_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
    index: usize,
) -> Option<Value<'ctx, B, C>> {
    match &value.data().kind {
        ValueKindData::Instruction(instruction) => {
            let slot = *instruction.kind.operand_ids().get(index)?;
            Some(value_from_slot(value, slot))
        }
        ValueKindData::Constant(ConstantData::Expr(expr)) => {
            Some(value_from_slot(value, *expr.operands.get(index)?))
        }
        _ => None,
    }
}

/// Argument `index` of a call/invoke/callbr.
fn call_argument<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    call: Value<'ctx, B, C>,
    index: usize,
) -> Option<Value<'ctx, B, C>> {
    let args = match instruction_kind(call)? {
        InstructionKindData::Call(data) => &data.args,
        InstructionKindData::Invoke(data) => &data.args,
        InstructionKindData::CallBr(data) => &data.args,
        _ => return None,
    };
    Some(value_from_slot(call, args.get(index)?.get()))
}

/// The base name of the intrinsic `call` invokes directly.
fn called_intrinsic_name<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    call: Value<'ctx, B, C>,
) -> Option<&'static str> {
    let callee = match instruction_kind(call)? {
        InstructionKindData::Call(data) => data.callee.get(),
        InstructionKindData::Invoke(data) => data.callee.get(),
        InstructionKindData::CallBr(data) => data.callee.get(),
        _ => return None,
    };
    let callee = value_from_slot(call, callee);
    Some(descriptor_for_callee(callee)?.id().base_name())
}

/// Ports `GetElementPtrInst::hasAllZeroIndices`.
fn gep_has_all_zero_indices<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &GepInstData,
) -> bool {
    data.indices
        .iter()
        .all(|index| is_zero_constant_int(value_from_slot(anchor, index.get())))
}

/// `dyn_cast<CallBase>(V)`.
fn is_call_base<'ctx, B: ModuleBrand + 'ctx, C: Capability>(value: Value<'ctx, B, C>) -> bool {
    matches!(
        instruction_kind(value),
        Some(
            InstructionKindData::Call(_)
                | InstructionKindData::Invoke(_)
                | InstructionKindData::CallBr(_)
        )
    )
}

/// The constant byte offset a `getelementptr` adds, or `None` when
/// `GEPOperator::accumulateConstantOffset` answers `false`.
fn gep_constant_offset<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    anchor: Value<'ctx, B, C>,
    data: &GepInstData,
    index_bits: u32,
    data_layout: &DataLayout,
) -> Option<ApInt> {
    let indices: Vec<ValueSlot> = data.indices.iter().map(|index| index.get()).collect();
    accumulate_constant_offset(
        Type::new(data.source_ty, module_ref(anchor)),
        &indices,
        index_bits,
        data_layout,
    )
}

fn element_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
) -> Option<Type<'ctx, B, C>> {
    let module = module_ref_from_type(ty);
    if let Some((element, _)) = ty.data().as_array() {
        return Some(Type::new(element, module));
    }
    let (element, _, _) = ty.data().as_vector()?;
    Some(Type::new(element, module))
}

/// The index width `DataLayout::getIndexTypeSizeInBits` gives for `ty`.
pub(crate) fn index_type_size_in_bits<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
    data_layout: &DataLayout,
) -> u32 {
    match ty.kind() {
        TypeKind::Pointer { addr_space } => data_layout.index_size_in_bits(addr_space),
        TypeKind::FixedVector | TypeKind::ScalableVector => match element_type(ty) {
            Some(element) => index_type_size_in_bits(element, data_layout),
            None => data_layout.index_size_in_bits(AddressSpace::DEFAULT),
        },
        _ => data_layout.index_size_in_bits(AddressSpace::DEFAULT),
    }
}

fn signed_ap_int(value: i64, bits: u32) -> ApInt {
    ApInt::from_words(64, &[value.cast_unsigned()]).sext_or_trunc(bits)
}

fn is_pointer<'ctx, B: ModuleBrand + 'ctx, C: Capability>(ty: Type<'ctx, B, C>) -> bool {
    matches!(ty.kind(), TypeKind::Pointer { .. })
}

fn instruction_kind<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Option<&'ctx InstructionKindData> {
    match &value.data().kind {
        ValueKindData::Instruction(instruction) => Some(&instruction.kind),
        _ => None,
    }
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
