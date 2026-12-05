//! Global-variable effect summaries from LLVM's GlobalsModRef.cpp.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use super::call_graph::{CallGraph, CallGraphAnalysis, CallGraphEdge, CallGraphNode, CallTarget};
use super::value_tracking::pointer_analysis::{
    MAX_LOOKUP_SEARCH_DEPTH, is_identified_object, strip_pointer_casts_for_alias_analysis,
    underlying_object, underlying_objects,
};
use super::value_tracking::{instruction_kind, value_from_slot};
use crate::attributes::{AllocFnKind, AttrKind, MemoryClass, MemoryEffects, ModRefInfo};
use crate::constant::{ConstantData, ConstantExprOpcode, null_pointer_address_space};
use crate::global_value::GlobalValue;
use crate::instr_types::{CallBaseParts, CastOpcode, Opcode, merged_function_memory_effects};
use crate::instruction::{InstructionKindData, InstructionView};
use crate::module::ModuleRef;
use crate::pass_manager::analysis_manager::{
    ModuleAnalysis, ModuleAnalysisInvalidator, ModuleAnalysisResult,
};
use crate::value::{ValueKindData, ValueSlot, ValueSlotAccess};
use crate::{
    AddrSpace, AddressSpace, Branded, Dyn, FunctionId, FunctionValue, GlobalId, GlobalVariable,
    IntrinsicId, IrError, IrResult, MemoryInstruction, MemoryLocation, ModuleAnalysisInput,
    ModuleAnalysisManager, ModuleBrand, ModuleId, ModuleView, PreservedAnalyses, ReadOnly,
    ReturnMarker, SizedType, Type, Value, ValueId, VerifiedRead,
};

// Shared by LLVM's non-escaping global and load walks (GlobalsModRef.cpp).
const NON_ESCAPING_GLOBAL_LOOKUP_LIMIT: u32 = 4;

/// Interprocedural summaries for memory effects and non-escaping global
/// variables. Like LLVM's FunctionInfo, the result is per function, with
/// callees' effects included. Use [GlobalsModRefRead] in a handler to have
/// the pass driver invalidate the analysis after edits.
#[derive(Branded)]
#[branded(Debug)]
pub struct GlobalsModRef<B: ModuleBrand> {
    module: ModuleId,
    local_function_addresses: LocalFunctionAddresses,
    tracked_globals: HashSet<GlobalId<B>>,
    functions: HashMap<FunctionId<Dyn, B>, Arc<FunctionInfo<B>>>,
}

impl<B: ModuleBrand> GlobalsModRef<B> {
    pub(super) fn check_module(&self, module: ModuleId) -> IrResult<()> {
        if self.module == module {
            Ok(())
        } else {
            Err(IrError::ForeignValueId)
        }
    }

    /// Globals for which the use walk could account for the address.
    pub fn tracked_globals(&self) -> impl ExactSizeIterator<Item = GlobalId<B>> + '_ {
        self.tracked_globals.iter().copied()
    }

    /// LLVM's GlobalsAAResult::getMemoryEffects bound. An absent summary
    /// must be interpreted as [MemoryEffects::unknown].
    ///
    /// # Errors
    /// Rejects a function ID from a different module.
    pub fn memory_effects<R: ReturnMarker>(
        &self,
        function: FunctionId<R, B>,
    ) -> IrResult<Option<MemoryEffects>> {
        function.check_module(self.module)?;
        Ok(self
            .functions
            .get(&function.as_dyn())
            .map(|info| MemoryEffects::from_mod_ref(info.effects)))
    }

    /// The contribution of a tracked global to the function's summary.
    ///
    /// The contribution includes references to the global made by callees.
    /// An actual call can also access the global through an incoming argument.
    /// To bound that call's effects, combine this contribution with an
    /// argument mod/ref query, as LLVM's GlobalsAAResult::getModRefInfo does.
    /// Returns `Ok(None)` when either the global or function lacks a summary.
    ///
    /// # Errors
    /// Rejects a function or global ID from a different module.
    pub fn global_mod_ref<R: ReturnMarker>(
        &self,
        function: FunctionId<R, B>,
        global: GlobalId<B>,
    ) -> IrResult<Option<ModRefInfo>> {
        function.check_module(self.module)?;
        global.check_module(self.module)?;
        Ok(self
            .functions
            .get(&function.as_dyn())
            .filter(|_| self.tracked_globals.contains(&global))
            .map(|info| info.global_mod_ref(global)))
    }

    pub(super) fn call_mod_ref<A: AddrSpace>(
        &self,
        instruction: &MemoryInstruction<'_, B>,
        location: &MemoryLocation<'_, A, B>,
    ) -> IrResult<Option<ModRefInfo>> {
        let site = instruction.instruction();
        let module = site.module();
        self.check_module(module.id())?;
        let pointer = module
            .try_view(location.pointer())
            .ok_or(IrError::ForeignValueId)?;
        let Some(call) = site.call_parts() else {
            return Ok(None);
        };
        Ok(Some(
            self.mod_ref_for_call(instruction, call, pointer.as_erased())
                .unwrap_or(ModRefInfo::ModRef),
        ))
    }

    /// GlobalsAAResult::getModRefInfo for locations based on global variables.
    fn mod_ref_for_call(
        &self,
        instruction: &MemoryInstruction<'_, B>,
        call: CallBaseParts<'_>,
        pointer: Value<'_, B, ReadOnly>,
    ) -> Option<ModRefInfo> {
        let global = underlying_object(pointer, MAX_LOOKUP_SEARCH_DEPTH);
        let Some(GlobalValue::Variable(global)) = GlobalValue::of(global) else {
            return None;
        };
        if !global.linkage().is_local()
            || matches!(
                self.local_function_addresses,
                LocalFunctionAddresses::MayEscape
            )
        {
            return None;
        }
        let site = instruction.instruction();
        let callee = call.called_function(site.module)?;
        if !self.tracked_globals.contains(&global.id()) {
            return None;
        }
        let info = self.functions.get(&callee.id())?;
        let caller = site.module().try_view(instruction.function())?;
        let effects = call.memory_effects(site.module);
        // Effects introduced at the call site are outside the callee summary.
        if !effects.does_not_access_memory()
            && (call.has_reading_operand_bundles(site.module)
                || call.has_clobbering_operand_bundles(site.module))
        {
            return None;
        }
        Some(
            info.global_mod_ref(global.id())
                | self.argument_mod_ref(site.to_erased(), call, caller, global, effects),
        )
    }

    /// GlobalsAAResult::getModRefInfoForArgument.
    fn argument_mod_ref<'read>(
        &self,
        site: Value<'read, B, ReadOnly>,
        call: CallBaseParts<'_>,
        caller: FunctionValue<'read, Dyn, B, ReadOnly>,
        global: GlobalVariable<'read, B, ReadOnly>,
        effects: MemoryEffects,
    ) -> ModRefInfo {
        if effects.does_not_access_memory() {
            return ModRefInfo::NoModRef;
        }
        let conservative = if effects.only_reads_memory() {
            ModRefInfo::Ref
        } else {
            ModRefInfo::ModRef
        };
        for argument in call.args {
            let argument = value_from_slot(site, argument.get());
            let objects = underlying_objects(argument, MAX_LOOKUP_SEARCH_DEPTH);
            if !objects.iter().copied().all(is_identified_object)
                && !objects.iter().copied().all(|object| {
                    let object = underlying_object(
                        strip_pointer_casts_for_alias_analysis(object),
                        MAX_LOOKUP_SEARCH_DEPTH,
                    );
                    if let Some(GlobalValue::Variable(other)) = GlobalValue::of(object)
                        && other.id() != global.id()
                        && self.tracked_globals.contains(&other.id())
                    {
                        return true;
                    }
                    is_non_escaping_global_no_alias(global, object, caller)
                })
            {
                return conservative;
            }
            if objects.iter().any(|object| *object == global.as_erased()) {
                return conservative;
            }
        }
        ModRefInfo::NoModRef
    }

    fn analyze(read: VerifiedRead<'_, B>, graph: &CallGraph<B>) -> Self {
        let module = ModuleRef::from(read.module());
        let mut tracked_globals = HashSet::new();
        let mut direct = HashMap::<_, FunctionInfo<B>>::new();

        // GlobalsAAResult::AnalyzeGlobals. Its local-function test uses the
        // same operand walk as globals, not CallGraph's address-taken policy.
        let local_function_addresses = if read
            .module()
            .functions()
            .map(|view| view.as_function())
            .filter(|function| function.linkage().is_local())
            .any(|function| {
                analyze_uses_of_pointer(module, function.slot_trusting_same_module()).is_none()
            }) {
            LocalFunctionAddresses::MayEscape
        } else {
            LocalFunctionAddresses::DoNotEscape
        };
        for global in module
            .globals()
            .filter(|global| global.linkage().is_local())
        {
            let Some(uses) = analyze_uses_of_pointer(module, global.slot_trusting_same_module())
            else {
                continue;
            };
            let id = global.id();
            tracked_globals.insert(id);
            for (function, effect) in uses {
                let effect = if global.is_constant() {
                    match effect {
                        ModRefInfo::Ref | ModRefInfo::ModRef => ModRefInfo::Ref,
                        ModRefInfo::Mod | ModRefInfo::NoModRef => continue,
                    }
                } else {
                    effect
                };
                direct.entry(function).or_default().add_global(id, effect);
            }
        }

        // GlobalsAAResult::AnalyzeCallGraph, callee components first.
        let mut functions = HashMap::new();
        for component in graph.components() {
            if let Some(info) =
                summarize_component(read.module(), graph, &component, &mut direct, &functions)
            {
                let info = Arc::new(info);
                for node in component {
                    if let CallGraphNode::Function(function) = node {
                        functions.insert(function, Arc::clone(&info));
                    }
                }
            }
        }
        Self {
            module: module.id(),
            local_function_addresses,
            tracked_globals,
            functions,
        }
    }
}

#[derive(Debug)]
enum LocalFunctionAddresses {
    DoNotEscape,
    MayEscape,
}

#[derive(Branded)]
#[branded(Debug)]
struct FunctionInfo<B: ModuleBrand> {
    effects: ModRefInfo,
    global_reads: GlobalReadScope,
    globals: HashMap<GlobalId<B>, ModRefInfo>,
}

/// FunctionInfo::MayReadAnyGlobal in GlobalsModRef.cpp.
#[derive(Clone, Copy, Debug)]
enum GlobalReadScope {
    TrackedEffects,
    AnyGlobal,
}

impl<B: ModuleBrand> Default for FunctionInfo<B> {
    fn default() -> Self {
        Self {
            effects: ModRefInfo::NoModRef,
            global_reads: GlobalReadScope::TrackedEffects,
            globals: HashMap::new(),
        }
    }
}

impl<B: ModuleBrand> FunctionInfo<B> {
    /// FunctionInfo::getModRefInfoForGlobal in GlobalsModRef.cpp.
    fn global_mod_ref(&self, global: GlobalId<B>) -> ModRefInfo {
        let fallback = match self.global_reads {
            GlobalReadScope::TrackedEffects => ModRefInfo::NoModRef,
            GlobalReadScope::AnyGlobal => ModRefInfo::Ref,
        };
        fallback
            | self
                .globals
                .get(&global)
                .copied()
                .unwrap_or(ModRefInfo::NoModRef)
    }

    fn add_global(&mut self, global: GlobalId<B>, effect: ModRefInfo) {
        union_effect(&mut self.globals, global, effect);
    }

    fn union(&mut self, other: &Self) {
        self.effects = self.effects | other.effects;
        if let GlobalReadScope::AnyGlobal = other.global_reads {
            self.global_reads = GlobalReadScope::AnyGlobal;
        }
        for (&global, &effect) in &other.globals {
            self.add_global(global, effect);
        }
    }

    /// The declaration and optnone branch of AnalyzeCallGraph.
    fn add_attribute_effects(
        &mut self,
        function: FunctionValue<'_, Dyn, B, ReadOnly>,
    ) -> Option<()> {
        let declaration = function.entry_block().is_none();
        let may_sync_or_callback = !declaration
            || !function.has_fn_attribute(AttrKind::NoSync)
            || !function.has_fn_attribute(AttrKind::NoCallback);
        let module = ModuleRef::from(function.module());
        let data = function.data();
        let effects = merged_function_memory_effects(
            module.module(),
            &data.attributes.borrow(),
            &data.function_attr_groups.borrow(),
        )
        .unwrap_or_else(MemoryEffects::unknown);
        let arg_memory_only = effects
            == MemoryEffects::none()
                .with_mod_ref(MemoryClass::ArgMem, effects.mod_ref(MemoryClass::ArgMem));
        if effects.does_not_access_memory() {
            return Some(());
        }
        if effects.only_reads_memory() {
            self.effects = self.effects | ModRefInfo::Ref;
            if !arg_memory_only && may_sync_or_callback {
                self.global_reads = GlobalReadScope::AnyGlobal;
            }
        } else {
            if may_sync_or_callback {
                return None;
            }
            self.effects = ModRefInfo::ModRef;
            if !arg_memory_only {
                self.global_reads = GlobalReadScope::AnyGlobal;
            }
        }
        Some(())
    }
}

fn union_effect<Key: Eq + Hash>(
    effects: &mut HashMap<Key, ModRefInfo>,
    key: Key,
    effect: ModRefInfo,
) {
    let entry = effects.entry(key).or_insert(ModRefInfo::NoModRef);
    *entry = *entry | effect;
}

fn summarize_component<B: ModuleBrand>(
    module: ModuleView<'_, B>,
    graph: &CallGraph<B>,
    component: &[CallGraphNode<B>],
    direct: &mut HashMap<FunctionId<Dyn, B>, FunctionInfo<B>>,
    functions: &HashMap<FunctionId<Dyn, B>, Arc<FunctionInfo<B>>>,
) -> Option<FunctionInfo<B>> {
    let mut info = FunctionInfo::default();
    let mut members = HashSet::new();
    for node in component {
        let CallGraphNode::Function(id) = *node else {
            return None;
        };
        members.insert(id);
        if let Some(seed) = direct.remove(&id) {
            info.union(&seed);
        }
    }
    for id in members.iter().copied() {
        let function = module.try_view(id)?;
        // A recursive component can mix linkage and attributes. An exact
        // representative cannot establish exactness for its callees.
        if !function.definition_is_exact() {
            return None;
        }
        if function.entry_block().is_none() || function.has_fn_attribute(AttrKind::OptimizeNone) {
            info.add_attribute_effects(function)?;
            continue;
        }
        for edge in graph.function_callees(id)? {
            let callee = match *edge {
                CallGraphEdge::Call {
                    target: CallTarget::Function(callee),
                    ..
                }
                | CallGraphEdge::Callback(callee) => callee,
                CallGraphEdge::Call {
                    target: CallTarget::External,
                    ..
                }
                | CallGraphEdge::ExternalDeclaration => return None,
            };
            if !members.contains(&callee) {
                info.union(functions.get(&callee)?);
            }
        }
        for block in function.basic_blocks() {
            for instruction in block.instructions() {
                if let Some(call) = instruction.call_parts() {
                    // A callee summary does not cover effects introduced by
                    // the caller's operand bundles.
                    if (call.has_reading_operand_bundles(instruction.module)
                        || call.has_clobbering_operand_bundles(instruction.module))
                        && !call
                            .memory_effects(instruction.module)
                            .does_not_access_memory()
                    {
                        return None;
                    }
                } else {
                    info.effects = info.effects | instruction.memory_mod_ref();
                }
            }
        }
    }
    Some(info)
}

/// The global-variable branch of GlobalsAAResult::AnalyzeUsesOfPointer.
fn analyze_uses_of_pointer<B: ModuleBrand>(
    module: ModuleRef<'_, B, ReadOnly>,
    global: ValueSlot,
) -> Option<HashMap<FunctionId<Dyn, B>, ModRefInfo>> {
    let context = module.context();
    let mut effects = HashMap::new();
    let mut pending = vec![global];
    let mut seen = HashSet::new();
    while let Some(pointer) = pending.pop() {
        if !seen.insert(pointer) {
            continue;
        }
        // A GlobalVariable itself carries its value type in llvmkit. Its
        // operand form is a pointer. Derived uses carry their own result type.
        if pointer != global
            && !Type::<B, ReadOnly>::new(context.value_data(pointer).ty, module).is_pointer()
        {
            return None;
        }
        let points_to = |operand| context.use_edge_target(operand) == pointer;
        let uses = context.use_list_of(pointer).borrow();
        for user in uses.iter().filter_map(|edge| edge.user()) {
            let effect = match &context.value_data(user).kind {
                ValueKindData::Instruction(instruction) => match &instruction.kind {
                    InstructionKindData::Load(_) => ModRefInfo::Ref,
                    // A store may use the same pointer in both operand roles.
                    InstructionKindData::Store(store)
                        if points_to(store.ptr.get()) && !points_to(store.value.get()) =>
                    {
                        ModRefInfo::Mod
                    }
                    InstructionKindData::Gep(gep) if points_to(gep.ptr.get()) => {
                        pending.push(user);
                        continue;
                    }
                    InstructionKindData::Cast(cast)
                        if matches!(cast.kind, CastOpcode::BitCast | CastOpcode::AddrSpaceCast) =>
                    {
                        pending.push(user);
                        continue;
                    }
                    InstructionKindData::Icmp(compare)
                        if matches!(
                            &context.value_data(compare.rhs.get()).kind,
                            ValueKindData::Constant(ConstantData::PointerNull)
                        ) =>
                    {
                        continue;
                    }
                    kind => {
                        let call = CallBaseParts::of(context, kind)?;
                        if call.opcode == Opcode::Call
                            && call.intrinsic_id(module) == Some(IntrinsicId::THREADLOCAL_ADDRESS)
                            && call
                                .args
                                .first()
                                .is_some_and(|operand| points_to(operand.get()))
                            && call.operand_bundles.is_empty()
                        {
                            pending.push(user);
                            continue;
                        }
                        call_argument_effect(module, call, pointer)?
                    }
                },
                ValueKindData::Constant(ConstantData::Expr(expression))
                    if matches!(
                        expression.opcode,
                        ConstantExprOpcode::GetElementPtr
                            | ConstantExprOpcode::BitCast
                            | ConstantExprOpcode::AddrSpaceCast
                    ) =>
                {
                    pending.push(user);
                    continue;
                }
                ValueKindData::Constant(_) if !constant_is_used(module, user) => continue,
                _ => return None,
            };
            if effect != ModRefInfo::NoModRef {
                let instruction = InstructionView::from_parts(user, module);
                let ValueKindData::BasicBlock(block) =
                    &context.value_data(instruction.parent_slot()?).kind
                else {
                    return None;
                };
                let function = FunctionValue::<Dyn, B, ReadOnly>::from_parts_unchecked(
                    (*block.parent.borrow())?,
                    module,
                );
                union_effect(&mut effects, function.id(), effect);
            }
        }
    }
    Some(effects)
}

fn call_argument_effect<B: ModuleBrand>(
    module: ModuleRef<'_, B, ReadOnly>,
    call: CallBaseParts<'_>,
    pointer: ValueSlot,
) -> Option<ModRefInfo> {
    let points_to = |operand| module.context().use_edge_target(operand) == pointer;
    if call
        .operand_bundles
        .iter()
        .any(|bundle| bundle.inputs().any(points_to))
    {
        return None;
    }
    let freed = call
        .allocation_kind(module)
        .filter(|kind| kind.contains(AllocFnKind::FREE))
        .and_then(|_| call.allocated_pointer_index(module));
    let mut effect = ModRefInfo::NoModRef;
    for (index, operand) in call.args.iter().enumerate() {
        if !points_to(operand.get()) {
            continue;
        }
        if freed == Some(index) {
            effect = effect | ModRefInfo::Mod;
        } else {
            let function = call.called_function(module)?;
            if function.entry_block().is_some()
                || !call.has_function_attribute(module, AttrKind::NoCallback)
                || !call.argument_does_not_capture(module, index)
            {
                return None;
            }
            effect = ModRefInfo::ModRef;
        }
    }
    Some(effect)
}

/// Constant::isConstantUsed (Constants.cpp), through LLVM user edges.
fn constant_is_used<B: ModuleBrand>(
    module: ModuleRef<'_, B, ReadOnly>,
    constant: ValueSlot,
) -> bool {
    let context = module.context();
    let mut pending = vec![constant];
    let mut seen = HashSet::new();
    while let Some(constant) = pending.pop() {
        if !seen.insert(constant) {
            continue;
        }
        for user in context
            .use_list_of(constant)
            .borrow()
            .iter()
            .filter_map(|edge| edge.user())
        {
            if !matches!(&context.value_data(user).kind, ValueKindData::Constant(_)) {
                return true;
            }
            pending.push(user);
        }
    }
    false
}

/// GlobalsAAResult::isNonEscapingGlobalNoAlias (GlobalsModRef.cpp).
fn is_non_escaping_global_no_alias<B: ModuleBrand>(
    global: GlobalVariable<'_, B, ReadOnly>,
    other: Value<'_, B, ReadOnly>,
    caller: FunctionValue<'_, Dyn, B, ReadOnly>,
) -> bool {
    if GlobalValue::of(other).is_none() && !other.ty().is_pointer() {
        return true;
    }

    let mut pending = vec![other];
    let mut seen = HashSet::from([other.id()]);
    // Both walks share LLVM's budget for loads, selects and phis.
    let mut depth = 0;
    while let Some(input) = pending.pop() {
        if let Some(other) = GlobalValue::of(input) {
            if let GlobalValue::Variable(other) = other
                && global.id() != other.id()
                && is_nonempty_global_definition(global)
                && is_nonempty_global_definition(other)
            {
                continue;
            }
            return false;
        }
        if is_escaping_root(input)
            || (null_pointer_address_space(input) == Some(AddressSpace::DEFAULT)
                && !caller.has_fn_attribute(AttrKind::NullPointerIsValid))
        {
            continue;
        }
        depth += 1;
        if depth > NON_ESCAPING_GLOBAL_LOOKUP_LIMIT {
            return false;
        }
        if let Some(InstructionKindData::Load(load)) = instruction_kind(input) {
            let pointer = underlying_object(
                value_from_slot(input, load.ptr.get()),
                MAX_LOOKUP_SEARCH_DEPTH,
            );
            if !non_escaping_global_no_alias_through_load(pointer, &mut depth) {
                return false;
            }
        } else if !enqueue_select_or_phi_inputs(input, &mut pending, &mut seen) {
            return false;
        }
    }
    true
}

fn is_nonempty_global_definition<B: ModuleBrand>(global: GlobalVariable<'_, B, ReadOnly>) -> bool {
    global.initializer().is_some_and(|initializer| {
        !GlobalValue::Variable(global).is_interposable()
            && SizedType::try_from(initializer.ty()).is_ok_and(|sized| {
                global
                    .module()
                    .data_layout()
                    .type_alloc_size(sized)
                    .known_min_value()
                    != 0
            })
    })
}

fn is_escaping_root<B: ModuleBrand>(value: Value<'_, B, ReadOnly>) -> bool {
    matches!(value.data().kind, ValueKindData::Argument { .. })
        || matches!(
            instruction_kind(value),
            Some(InstructionKindData::Call(_) | InstructionKindData::Invoke(_))
        )
}

/// isNonEscapingGlobalNoAliasWithLoad (GlobalsModRef.cpp).
fn non_escaping_global_no_alias_through_load<B: ModuleBrand>(
    pointer: Value<'_, B, ReadOnly>,
    depth: &mut u32,
) -> bool {
    let mut pending = vec![pointer];
    let mut seen = HashSet::from([pointer.id()]);
    while let Some(input) = pending.pop() {
        if GlobalValue::of(input).is_some() || is_escaping_root(input) {
            continue;
        }
        *depth += 1;
        if *depth > NON_ESCAPING_GLOBAL_LOOKUP_LIMIT {
            return false;
        }
        if let Some(InstructionKindData::Load(load)) = instruction_kind(input) {
            pending.push(underlying_object(
                value_from_slot(input, load.ptr.get()),
                MAX_LOOKUP_SEARCH_DEPTH,
            ));
        } else if !enqueue_select_or_phi_inputs(input, &mut pending, &mut seen) {
            return false;
        }
    }
    true
}

fn enqueue_select_or_phi_inputs<'read, B: ModuleBrand>(
    value: Value<'read, B, ReadOnly>,
    pending: &mut Vec<Value<'read, B, ReadOnly>>,
    seen: &mut HashSet<ValueId<B>>,
) -> bool {
    let mut enqueue = |slot| {
        let input = underlying_object(value_from_slot(value, slot), MAX_LOOKUP_SEARCH_DEPTH);
        if seen.insert(input.id()) {
            pending.push(input);
        }
    };
    match instruction_kind(value) {
        Some(InstructionKindData::Select(select)) => {
            enqueue(select.true_val.get());
            enqueue(select.false_val.get());
        }
        Some(InstructionKindData::Phi(phi)) => {
            for (incoming, _) in phi.incoming.borrow().iter() {
                enqueue(incoming.get());
            }
        }
        _ => return false,
    }
    true
}

/// Module analysis implementing the global-variable effect portion of LLVM's
/// GlobalsAA. The manager supplies the existing eager [CallGraphAnalysis].
#[derive(Debug, Clone, Copy, Default)]
pub struct GlobalsModRefAnalysis;

/// Typed handler input. Register [GlobalsModRefAnalysis] with
/// [Analyses](crate::Analyses) before running the handler.
pub type GlobalsModRefRead<'read, B> =
    ModuleAnalysisInput<'read, B, GlobalsModRefAnalysis, GlobalsModRef<B>>;

impl<B: ModuleBrand> GlobalsModRefRead<'_, B> {
    /// Bounds the effects of a call, invoke, or callbr on a memory location.
    ///
    /// Returns `Ok(None)` for a non-call instruction. A call whose effects
    /// cannot be narrowed returns `Some(ModRefInfo::ModRef)`, the GlobalsAA
    /// fallback. The query combines callee effects with the actual arguments.
    ///
    /// # Errors
    /// Rejects an instruction or location from a different module.
    pub fn call_mod_ref<A: AddrSpace>(
        &self,
        instruction: &MemoryInstruction<'_, B>,
        location: &MemoryLocation<'_, A, B>,
    ) -> IrResult<Option<ModRefInfo>> {
        self.result().call_mod_ref(instruction, location)
    }
}

impl<'ctx, B: ModuleBrand> ModuleAnalysis<'ctx, B> for GlobalsModRefAnalysis {
    type Result = GlobalsModRef<B>;

    fn run<'read>(
        &self,
        module: ModuleView<'read, B>,
        manager: &mut ModuleAnalysisManager<'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'read,
    {
        let read = VerifiedRead::for_pass(module)?;
        manager.ensure_registered_default::<CallGraphAnalysis>();
        let graph = manager.result_view::<CallGraphAnalysis>(module)?;
        Ok(GlobalsModRef::analyze(read, graph))
    }
}

impl<'ctx, B: ModuleBrand> ModuleAnalysisResult<'ctx, B> for GlobalsModRef<B> {
    fn invalidate<'read>(
        &mut self,
        _module: ModuleView<'read, B>,
        _preserved: &PreservedAnalyses,
        invalidator: &mut ModuleAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'read,
    {
        if !invalidator.consulted_result_preserved() {
            return Ok(true);
        }
        invalidator.invalidate::<CallGraphAnalysis>()
    }
}
