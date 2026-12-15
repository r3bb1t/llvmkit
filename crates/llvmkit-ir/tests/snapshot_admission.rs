//! Module and function boundaries of owned graph snapshots.

use llvmkit_ir::{
    AssumptionCache, AttrIndex, AttrKind, Attribute, BasicBlockEdge, BlockId, Classified,
    DomConditionCache, DominatorTree, Dyn, DynBrand, FunctionCfg, FunctionValue, InstructionKind,
    InstructionView, IntPredicate, IntValue, IntrinsicId, IrBuilder, IrResult, LayoutToken, Module,
    OperandRole, Value, is_valid_assume_for_context, will_not_free_between,
};

struct Body<'m> {
    function: FunctionValue<'m, Dyn, DynBrand>,
    argument: Value<'m, DynBrand>,
    entry: BlockId<Dyn, DynBrand>,
    exit: BlockId<Dyn, DynBrand>,
    comparison: InstructionView<'m, DynBrand>,
    assume: InstructionView<'m, DynBrand>,
    branch: InstructionView<'m, DynBrand>,
    ret: InstructionView<'m, DynBrand>,
    edge: BasicBlockEdge<DynBrand>,
}

fn body<'m>(layout: &mut LayoutToken<'m, DynBrand>, name: &str) -> IrResult<Body<'m>> {
    let ir = layout.module();
    let integer = ir.i32_type();
    let signature = ir.function_type(integer, [integer.as_type()])?;
    let function = layout
        .globals()
        .function_builder::<Dyn, _>(name, signature)
        .attribute(
            AttrIndex::Function,
            Attribute::enum_attr(AttrKind::NoSync).unwrap(),
        )
        .build()?;
    let function = ir.resolve(function)?;
    let argument = function.param(0)?.as_erased();
    let input = IntValue::<i32, _>::try_from(argument)?;
    let start = function.append_basic_block(layout, "entry")?;
    let yes = function.append_basic_block(layout, "yes")?;
    let no = function.append_basic_block(layout, "no")?;
    let entry = start.id();
    let exit = yes.id();
    let mut builder = IrBuilder::at_end(layout, start)?;
    let cmp = builder.int_cmp(IntPredicate::Eq, input, 0i32, "cmp")?;
    let assume = builder.intrinsic_call_by_id(
        IntrinsicId::lookup("llvm.assume").unwrap(),
        "llvm.assume",
        [cmp],
        "",
    )?;
    let comparison = InstructionView::try_from(ir.resolve(cmp)?.as_erased())?;
    let assume = InstructionView::try_from(ir.resolve(assume)?.call().to_erased())?;
    let (_, branch) = builder.cond_br(cmp, exit, no.id())?;
    let (_, ret) = IrBuilder::at_end(layout, yes)?.ret(input)?;
    IrBuilder::at_end(layout, no)?.ret(input)?;
    let cfg = FunctionCfg::new(function)?;
    let edge = cfg.edges().find(|edge| edge.end() == exit).unwrap();
    Ok(Body {
        function,
        argument,
        entry,
        exit,
        comparison,
        assume,
        branch: branch.as_view(),
        ret: ret.as_view(),
        edge,
    })
}

fn check_membership(local: &Body<'_>, other: &Body<'_>) -> IrResult<()> {
    let tree = DominatorTree::new(local.function)?;
    let use_edge = local
        .ret
        .classify()
        .operand_occurrence(OperandRole::ReturnValue)?
        .expect("local return has a value");
    let other_use = other
        .ret
        .classify()
        .operand_occurrence(OperandRole::ReturnValue)?
        .expect("other return has a value");
    assert!(tree.dominates_block(local.entry, local.exit));
    assert!(tree.dominates_instruction(&local.comparison, &local.assume));
    assert!(tree.dominates_instruction_block(&local.assume, local.exit));
    assert!(tree.dominates_use(local.argument, use_edge));
    assert!(tree.dominates_use(local.comparison.to_erased(), use_edge));
    assert!(tree.dominates_edge(local.edge, local.exit));
    assert!(tree.dominates_edge_use(local.edge, use_edge));

    assert!(!tree.is_reachable_from_entry(other.entry));
    assert!(!tree.dominates_block(other.entry, other.entry));
    assert!(!tree.dominates_block(local.entry, other.exit));
    assert!(!tree.properly_dominates_block(local.entry, other.exit));
    assert!(!tree.dominates_block(other.entry, local.exit));
    assert!(!tree.dominates_instruction(&local.comparison, &other.assume));
    assert!(!tree.dominates_instruction(&other.comparison, &local.assume));
    assert!(!tree.dominates_instruction_block(&local.assume, other.exit));
    assert!(!tree.dominates_instruction_block(&other.assume, local.exit));
    assert!(!tree.dominates_use(other.argument, use_edge));
    assert!(!tree.dominates_use(local.argument, other_use));
    assert!(!tree.dominates_use(other.comparison.to_erased(), use_edge));
    assert!(!tree.dominates_use(local.comparison.to_erased(), other_use));
    assert!(!tree.dominates_edge(local.edge, other.exit));
    assert!(!tree.dominates_edge(other.edge, local.exit));
    assert!(!tree.dominates_edge_use(local.edge, other_use));
    assert!(!tree.dominates_edge_use(other.edge, use_edge));
    Ok(())
}

/// llvmkit-specific. LLVM unittests/IR/DominatorTreeTest.cpp exercises
/// Unreachable, ValueDomination and EdgeDomination with pointer identities.
/// Dynamic modules can instead assign the same slot to unrelated objects.
#[test]
fn matching_slots_do_not_prove_snapshot_membership() -> IrResult<()> {
    let mut left = Module::dynamic("left")?;
    let mut right = Module::dynamic("right")?;
    let local = body(&mut left.layout_token(), "f")?;
    let other = body(&mut right.layout_token(), "f")?;
    check_membership(&local, &other)
}

/// llvmkit-specific. LLVM unittests/IR/DominatorTreeTest.cpp Unreachable
/// concerns blocks in the function, distinct from a missing snapshot member.
#[test]
fn absent_blocks_and_uses_are_not_unreachable_members() -> IrResult<()> {
    let mut module = Module::dynamic("local")?;
    let mut layout = module.layout_token();
    let local = body(&mut layout, "f")?;
    let other = body(&mut layout, "g")?;
    check_membership(&local, &other)?;

    let mut tree = DominatorTree::new(local.function)?;
    let late = local.function.append_basic_block(&mut layout, "late")?;
    let id = late.id();
    let (_, late_ret) = IrBuilder::at_end(&mut layout, late)?.ret(local.argument)?;
    assert!(!tree.dominates_block(local.entry, id));
    assert!(!tree.dominates_instruction(&local.comparison, &late_ret.as_view()));
    tree.recalculate(local.function)?;
    assert!(!tree.is_reachable_from_entry(id));
    assert!(tree.dominates_block(local.entry, id));
    assert!(tree.dominates_instruction(&local.comparison, &late_ret.as_view()));
    assert!(!tree.dominates_instruction(&other.comparison, &late_ret.as_view()));
    Ok(())
}

/// llvmkit-specific. The pointers in LLVM Analysis/AssumptionCache.h and
/// Analysis/DomConditionCache.h distinguish objects from different modules.
#[test]
fn caches_never_rebind_an_assumption_or_branch_in_another_module() -> IrResult<()> {
    let mut left = Module::dynamic("left")?;
    let mut right = Module::dynamic("right")?;
    let local = body(&mut left.layout_token(), "f")?;
    let other = body(&mut right.layout_token(), "f")?;
    let assumptions = AssumptionCache::new(local.function.into())?;
    let record = assumptions.assumptions_for(local.argument)[0];
    assert!(record.assume(local.argument.module().into()).is_some());
    assert!(record.assume(other.argument.module().into()).is_none());
    assert_eq!(
        assumptions
            .assumptions(local.argument.module().into())
            .count(),
        1
    );
    assert_eq!(
        assumptions
            .assumptions(other.argument.module().into())
            .count(),
        0
    );
    assert!(assumptions.assumptions_for(other.argument).is_empty());

    let mut branches = DomConditionCache::new();
    branches.register_branch(local.branch.to_erased());
    assert_eq!(branches.conditions_for(local.argument).len(), 1);
    assert_eq!(branches.conditions_for(other.argument).len(), 0);
    branches.register_branch(other.branch.to_erased());
    assert_eq!(
        branches.conditions_for(other.argument).next(),
        Some(other.branch.to_erased())
    );
    assert_eq!(
        branches.conditions_for(local.argument).next(),
        Some(local.branch.to_erased())
    );
    Ok(())
}

/// llvmkit-specific. LLVM test/Analysis/ValueTracking/assume.ll and
/// ValueTracking.cpp's isValidAssumeForContext and willNotFreeBetween
/// reason about positions in the same function.
#[test]
fn assumption_ranges_require_a_common_function() -> IrResult<()> {
    let mut left = Module::dynamic("left")?;
    let mut right = Module::dynamic("right")?;
    let mut layout = left.layout_token();
    let local = body(&mut layout, "f")?;
    let sibling = body(&mut layout, "g")?;
    let other = body(&mut right.layout_token(), "f")?;
    assert!(is_valid_assume_for_context(
        &local.assume,
        &local.branch,
        None,
        false
    ));
    assert!(will_not_free_between(&local.assume, &local.branch));
    for alien in [sibling, other] {
        assert!(!is_valid_assume_for_context(
            &local.assume,
            &alien.branch,
            None,
            false
        ));
        assert!(!will_not_free_between(&local.assume, &alien.branch));
        let tree = DominatorTree::new(alien.function)?;
        assert!(!is_valid_assume_for_context(
            &local.assume,
            &local.ret,
            Some(&tree),
            false
        ));
    }
    Ok(())
}

/// llvmkit-specific analogue of llvm/Analysis/AssumptionCache.h WeakVH.
/// An owned snapshot keeps its historical positions, but a cache lookup
/// cannot issue a live view of a removed instruction.
#[test]
fn erased_assumptions_and_branches_are_not_reissued() -> IrResult<()> {
    let mut module = Module::dynamic("cache")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.i32_type();
    let signature = ir.function_type(integer, [integer.as_type()])?;
    let function = ir.resolve(layout.globals().add_function_dyn(
        "f",
        signature,
        llvmkit_ir::Linkage::External,
    )?)?;
    let arg = function.param(0)?.as_erased();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let exit = function.append_basic_block(&mut layout, "exit")?;
    let mut builder = IrBuilder::at_end(&mut layout, entry)?;
    let cmp = builder.int_cmp(
        IntPredicate::Ne,
        IntValue::<i32, _>::try_from(arg)?,
        0i32,
        "cmp",
    )?;
    builder.intrinsic_call_by_id(
        IntrinsicId::lookup("llvm.assume").unwrap(),
        "llvm.assume",
        [cmp],
        "",
    )?;
    let cache = AssumptionCache::new(function.into())?;
    let record = cache.assumptions_for(arg)[0];
    let cursor = llvmkit_ir::iter::BlockCursor::at_start(builder.into_insert_block());
    let (comparison, cursor) = cursor.step().unwrap();
    let (call, cursor) = cursor.step().unwrap();
    let tree = DominatorTree::new(function)?;
    let old_call = call.as_view();
    assert!(tree.dominates_instruction(&comparison.as_view(), &old_call));
    assert!(record.assume(ir.as_view().into()).is_some());
    call.erase_from_parent(&mut layout)?;
    assert!(tree.dominates_instruction(&comparison.as_view(), &old_call));
    assert!(!DominatorTree::new(function)?.dominates_instruction(&comparison.as_view(), &old_call));
    assert!(record.assume(ir.as_view().into()).is_none());
    assert_eq!(cache.assumptions(ir.as_view().into()).count(), 0);

    let (_, branch) =
        IrBuilder::at_end(&mut layout, cursor.into_block())?.cond_br(cmp, exit.id(), exit.id())?;
    let mut branches = DomConditionCache::new();
    branches.register_branch(branch.to_erased());
    assert_eq!(branches.conditions_for(arg).len(), 1);
    branch.erase_from_parent(&mut layout)?;
    assert_eq!(branches.conditions_for(arg).len(), 0);
    Ok(())
}

/// llvmkit-specific. LLVM unittests/IR/DominatorTreeTest.cpp PHIs uses
/// operand occurrences on incoming edges. A later incoming has no use
/// position in a tree captured before that edge existed.
#[test]
fn a_new_phi_use_does_not_fall_back_to_the_recorded_parent() -> IrResult<()> {
    let mut module = Module::dynamic("phi")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.i32_type();
    let signature = ir.function_type(integer, [integer.as_type()])?;
    let function = ir.resolve(layout.globals().add_function_dyn(
        "f",
        signature,
        llvmkit_ir::Linkage::External,
    )?)?;
    let arg = function.param(0)?.as_erased();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let (join, params) = IrBuilder::new_for::<Dyn>(&mut layout).append_block_with_params(
        function,
        &[integer.as_type()],
        "join",
    )?;
    let before = DominatorTree::new(function)?;
    let cfg = FunctionCfg::new(function)?;
    let entry_id = entry.id();
    let join_id = join.id();
    IrBuilder::at_end(&mut layout, entry)?.br_with_args(join_id, &[arg])?;
    IrBuilder::at_end(&mut layout, join)?.ret(params[0])?;
    let phi = InstructionView::try_from(params[0])?;
    let incoming = phi
        .classify()
        .operand_occurrences()?
        .next()
        .expect("the join has one incoming value");
    assert_eq!(
        incoming.role(),
        OperandRole::PhiIncoming {
            predecessor: entry_id,
            index: 0,
        }
    );
    let after = DominatorTree::new(function)?;
    let updated = FunctionCfg::new(function)?;
    let edge = updated.edges().next().unwrap();
    assert_eq!(cfg.successors(entry_id).len(), 0);
    assert_eq!(updated.successors(entry_id).next(), Some(join_id));
    assert!(!before.dominates_use(arg, incoming));
    assert!(!before.dominates_edge_use(edge, incoming));
    assert!(after.dominates_use(arg, incoming));
    assert!(after.dominates_edge_use(edge, incoming));
    Ok(())
}

/// llvmkit-specific. `llvm/lib/IR/Instructions.cpp::PHINode::removeIncomingValue`
/// backfills from the last input. As in `llvm/unittests/IR/DominatorTreeTest.cpp`
/// PHIs, the predecessor determines where the use occurs.
#[test]
fn a_backfilled_phi_input_cannot_reuse_the_removed_occurrence() -> IrResult<()> {
    let mut module = Module::dynamic("phi-backfill")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.i32_type();
    let signature = ir.function_type(integer, [integer.as_type()])?;
    let function = ir.resolve(layout.globals().add_function_dyn(
        "f",
        signature,
        llvmkit_ir::Linkage::External,
    )?)?;
    let input = function.param(0)?.as_erased();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let other = function.append_basic_block(&mut layout, "other")?;
    let join = function.append_basic_block(&mut layout, "join")?;
    let entry_id = entry.id();
    let other_id = other.id();
    IrBuilder::at_end(&mut layout, entry)?.cond_br(true, join.id(), other_id)?;
    IrBuilder::at_end(&mut layout, other)?.br(join.id())?;
    // Both edges supply the same value. Only their predecessors distinguish
    // the two observations at index zero.
    let builder = IrBuilder::at_end(&mut layout, join)?;
    let id = builder.int_phi_dyn(integer.as_dyn(), "incoming")?;
    builder.phi_add_incoming_from_value(id, input, entry_id)?;
    builder.phi_add_incoming_from_value(id, input, other_id)?;
    builder.ret(ir.resolve(id)?.as_int_value())?;

    let classified = ir.resolve(id)?.as_view().classify();
    let Classified::Inst(InstructionKind::Phi(phi)) = &classified else {
        panic!("expected the join phi");
    };
    let first = OperandRole::PhiIncoming {
        predecessor: entry_id,
        index: 0,
    };
    let removed = classified.operand_occurrence(first)?.unwrap();
    let before = DominatorTree::new(function)?;
    let edge = FunctionCfg::new(function)?
        .edges()
        .find(|edge| edge.start() == other_id)
        .unwrap();
    assert!(before.dominates_use(input, removed));
    assert!(!before.dominates_edge_use(edge, removed));

    // Restore the removed input at the end so both snapshots have the same CFG.
    let value = phi.remove_incoming(&mut layout, 0)?;
    IrBuilder::new_for::<Dyn>(&mut layout).phi_add_incoming_from_value(id, value, entry_id)?;
    assert!(classified.operand_occurrence(first)?.is_none());
    let current = classified
        .operand_occurrence(OperandRole::PhiIncoming {
            predecessor: other_id,
            index: 0,
        })?
        .unwrap();
    assert_eq!(removed.operand_id(), current.operand_id());
    let after = DominatorTree::new(function)?;
    assert!(after.dominates_use(input, current));
    assert!(after.dominates_edge_use(edge, current));
    assert!(!after.dominates_use(input, removed));
    assert!(!after.dominates_edge_use(edge, removed));
    assert!(before.dominates_use(input, removed));
    assert!(!before.dominates_use(input, current));
    module.verify().map(|_| ())
}

/// llvmkit-specific. LLVM ValueTracking.cpp computeKnownBitsFromContext
/// compares branch and context parents by identity in the supplied tree.
#[test]
fn branch_facts_require_the_tree_and_context_to_share_the_branch_owner() -> IrResult<()> {
    use llvmkit_ir::{KnownBits, ValueTrackingQuery, compute_known_bits_from_context};

    let mut left = Module::dynamic("left")?;
    let mut right = Module::dynamic("right")?;
    let local = body(&mut left.layout_token(), "f")?;
    let other = body(&mut right.layout_token(), "f")?;
    let layout = local.argument.module().data_layout();
    let mut branches = DomConditionCache::new();
    branches.register_branch(local.branch.to_erased());
    let tree = DominatorTree::new(local.function)?;
    let foreign = DominatorTree::new(other.function)?;
    let facts = |context: &InstructionView<'_, DynBrand>, tree: &DominatorTree| {
        compute_known_bits_from_context(
            local.argument,
            KnownBits::unknown(32),
            &ValueTrackingQuery::new(&layout)
                .with_dominating_conditions(&branches)
                .with_context_instruction(context)
                .with_dominator_tree(tree),
        )
    };
    assert!(facts(&local.ret, &tree).is_zero());
    assert!(facts(&other.ret, &tree).is_unknown());
    assert!(facts(&local.ret, &foreign).is_unknown());
    assert!(facts(&other.ret, &foreign).is_unknown());
    Ok(())
}
