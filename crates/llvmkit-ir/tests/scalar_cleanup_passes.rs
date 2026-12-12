use llvmkit_ir::{
    Align, Analyses, AtomicOrdering, Dyn, IntPredicate, IntValue, IrBuilder, IrError, Linkage,
    NoFolder, PointerValue, SyncScope, Value, module_new, run_function_pass,
};
use llvmkit_transforms::{InstSimplifyPass, dce};

/// Port of `llvm/lib/Transforms/Scalar/InstSimplifyPass.cpp::runImpl` and
/// `llvm/include/llvm/Analysis/InstructionSimplify.h`: simplification may
/// replace an instruction with a constant instead of materialising new IR.
#[test]
fn instsimplify_pass_folds_constant_add() -> Result<(), IrError> {
    let mut module = module_new!("instsimplify-pass")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let sum =
        b.int_add::<i32, _, _, _>(i32_ty.const_int(40_u32), i32_ty.const_int(2_u32), "sum")?;
    b.ret(sum)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let unverified = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?;
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    assert_eq!(
        text,
        concat!(
            "; ModuleID = 'instsimplify-pass'\n",
            "\n",
            "define i32 @f() {\n",
            "entry:\n",
            "  ret i32 42\n",
            "}\n",
        )
    );
    assert!(!text.contains("%sum"), "{text}");
    Ok(())
}

/// Worklist user-cascade lock (design spec `docs/design/worklist-erase-safe-cursor-design.md`,
/// Testing → Cascade-tests). InstSimplify seeds the worklist in program order and
/// drains it LIFO, so a dependent user is popped *before* its def: here `%b` pops
/// first and cannot fold (its operand `%a` is not yet constant), then `%a` folds to
/// `3`. The only reason `%b` gets a second, fold-succeeding visit is that
/// `FnPatch::replace_all_uses` re-queues `%a`'s former users (`%b`) after the RAUW.
/// Mirrors `InstSimplifyPass::runImpl`'s use-list-driven re-simplification: folding
/// one instruction must revisit its users so a dependent chain reaches the fixpoint.
/// Without that user push the pass stops one fold short (`%b = add i32 3, 10`),
/// diverging from the restart-scan fixpoint — this test locks the push.
#[test]
fn instsimplify_user_cascade_folds_dependent_add_chain() -> Result<(), IrError> {
    let mut module = module_new!("instsimplify-user-cascade")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    // %a = add i32 1, 2  (used only by %b)
    let a = b.int_add::<i32, _, _, _>(i32_ty.const_int(1_u32), i32_ty.const_int(2_u32), "a")?;
    // %b = add i32 %a, 10  (used only by the return) — depends on %a.
    let bb = b.int_add::<i32, _, _, _>(a, i32_ty.const_int(10_u32), "b")?;
    b.ret(bb)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let unverified = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?;
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    // The whole chain collapses to the single folded constant.
    assert_eq!(
        text,
        concat!(
            "; ModuleID = 'instsimplify-user-cascade'\n",
            "\n",
            "define i32 @f() {\n",
            "entry:\n",
            "  ret i32 13\n",
            "}\n",
        )
    );
    // No add survives: %b must have been revisited and folded, not left as
    // `add i32 3, 10` (the fixpoint-short output when the user push is absent).
    assert!(!text.contains("add"), "{text}");
    assert!(!text.contains("%a"), "{text}");
    assert!(!text.contains("%b"), "{text}");
    Ok(())
}

/// Port of `llvm/lib/Transforms/Scalar/DCE.cpp::DCEInstruction` and
/// `llvm/lib/Transforms/Scalar/DCE.cpp::eliminateDeadCode`: recursively dead
/// side-effect-free instructions are erased while stores remain live.
#[test]
fn dce_pass_erases_dead_integer_chain_and_preserves_store() -> Result<(), IrError> {
    let mut module = module_new!("dce-pass")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(m.void_type().as_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let slot = b.alloca(i32_ty, "slot")?;
    b.store(i32_ty.const_int(7_u32), slot)?;
    let dead0 =
        b.int_add::<i32, _, _, _>(i32_ty.const_int(10_u32), i32_ty.const_int(20_u32), "dead0")?;
    let _dead1 = b.int_mul::<i32, _, _, _>(dead0, i32_ty.const_int(3_u32), "dead1")?;
    b.ret_void()?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let unverified = run_function_pass(dce(), verified, f, &mut analyses)?;
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    assert!(text.contains("%slot = alloca i32"), "{text}");
    assert!(text.contains("store i32 7, ptr %slot"), "{text}");
    assert!(text.contains("ret void"), "{text}");
    assert!(!text.contains("dead0"), "{text}");
    assert!(!text.contains("dead1"), "{text}");
    Ok(())
}

/// llvmkit-specific single-pass driver smoke test combining
/// `llvm/lib/Transforms/Scalar/InstSimplifyPass.cpp::runImpl` and
/// `llvm/lib/Transforms/Scalar/DCE.cpp::eliminateDeadCode`: instsimplify folds
/// the live add to a constant, then dce erases the now-dead chain. Each pass
/// downgrades the module, so it is re-verified before the next runs.
#[test]
fn instsimplify_and_dce_pipeline_folds_and_erases() -> Result<(), IrError> {
    let mut module = module_new!("scalar-cleanup")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let folded =
        b.int_add::<i32, _, _, _>(i32_ty.const_int(40_u32), i32_ty.const_int(2_u32), "folded")?;
    let dead0 =
        b.int_add::<i32, _, _, _>(i32_ty.const_int(1_u32), i32_ty.const_int(2_u32), "dead0")?;
    let _dead1 = b.int_mul::<i32, _, _, _>(dead0, i32_ty.const_int(3_u32), "dead1")?;
    b.ret(folded)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let after_instsimplify = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?;
    let reverified = after_instsimplify.verify()?;
    let after_dce = run_function_pass(dce(), reverified, f, &mut analyses)?;
    let reverified = after_dce.verify()?;
    let text = format!("{reverified}");

    assert!(text.contains("ret i32 42"), "{text}");
    assert!(!text.contains("folded"), "{text}");
    assert!(!text.contains("dead0"), "{text}");
    assert!(!text.contains("dead1"), "{text}");
    Ok(())
}

/// Port of `ConstantFolding.cpp::ConstantFoldLoadFromConstPtr` +
/// `GlobalValue::hasDefinitiveInitializer` through the pass pipeline:
/// instsimplify keeps a load from an interposable (weak) constant global —
/// the linker may select a different definition — while a load from a strong
/// definition still folds away.
#[test]
fn instsimplify_pass_keeps_load_from_interposable_constant_global() -> Result<(), IrError> {
    let mut module = module_new!("instsimplify-weak-global")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let weak = key
        .globals()
        .add_global_constant("weak_g", i32_ty.const_int(42_i32))?;
    key.globals()
        .edit_global(weak)?
        .set_linkage(Linkage::WeakAny)?;
    let strong = key
        .globals()
        .add_global_constant("strong_g", i32_ty.const_int(7_i32))?;
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let weak_ptr = PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(
        m.resolve(weak)?.as_global_constant_ptr().as_erased(),
    )?;
    let strong_ptr = PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(
        m.resolve(strong)?.as_global_constant_ptr().as_erased(),
    )?;
    let w = IntValue::try_from(b.resolve(b.load(i32_ty.as_type(), weak_ptr, "w")?)?)?;
    let s = IntValue::try_from(b.resolve(b.load(i32_ty.as_type(), strong_ptr, "s")?)?)?;
    let sum = b.int_add::<i32, _, _, _>(w, s, "sum")?;
    b.ret(sum)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let unverified = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?;
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    assert!(
        text.contains("%w = load i32, ptr @weak_g"),
        "weak-global load must survive:\n{text}"
    );
    assert!(
        !text.contains("%s = load"),
        "strong-global load must fold away:\n{text}"
    );
    assert!(text.contains("%sum = add i32 %w, 7"), "{text}");
    Ok(())
}

/// Matches `wouldInstructionBeTriviallyDead` via `LoadInst::isUnordered`: an
/// unused unordered atomic load has no memory-ordering side effects and is
/// removed, while an ordered (monotonic) atomic load and a volatile load are
/// kept. The three loads are constructed through the
/// [`llvmkit_ir::LoadBuilder`] chain.
#[test]
fn dce_removes_unordered_atomic_load_keeps_ordered_and_volatile() -> Result<(), IrError> {
    let mut module = module_new!("dce-loads")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type().as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let _u = b
        .load_from(p)
        .atomic(AtomicOrdering::Unordered)
        .sync_scope(SyncScope::System)
        .align(Align::new(4)?)
        .int::<i32>("u")?;
    let _mo = b
        .load_from(p)
        .atomic(AtomicOrdering::Monotonic)
        .sync_scope(SyncScope::System)
        .align(Align::new(4)?)
        .int::<i32>("mo")?;
    let _v = b.load_from(p).volatile().erased(i32_ty, "v")?;
    b.ret_void()?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let reverified = run_function_pass(dce(), verified, f, &mut analyses)?.verify()?;
    let text = format!("{reverified}");

    assert!(
        !text.contains("%u ="),
        "unordered atomic load should be removed:\n{text}"
    );
    assert!(
        text.contains("%mo = load atomic"),
        "ordered atomic load must be kept:\n{text}"
    );
    assert!(
        text.contains("%v = load volatile"),
        "volatile load must be kept:\n{text}"
    );
    Ok(())
}

/// Negative DCE coverage: side-effecting instructions (store, fence, call)
/// are never trivially dead, matching `wouldInstructionBeTriviallyDead`.
#[test]
fn dce_keeps_store_fence_and_call() -> Result<(), IrError> {
    let mut module = module_new!("dce-effects")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type().as_type();
    let sink_ty = m.function_type_no_parameters(void_ty)?;
    let sink = key
        .globals()
        .add_function_dyn("sink", sink_ty, Linkage::External)?;
    let fn_ty = m.function_type(void_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    b.store(i32_ty.const_int(1_u32), p)?;
    b.fence(
        AtomicOrdering::SequentiallyConsistent,
        SyncScope::System,
        "",
    )?;
    b.call_dyn::<Dyn, _, _, _, _>(sink, Vec::<Value<'_, _>>::new(), "")?;
    b.ret_void()?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let reverified = run_function_pass(dce(), verified, f, &mut analyses)?.verify()?;
    let text = format!("{reverified}");

    assert!(text.contains("store i32 1"), "store kept:\n{text}");
    assert!(text.contains("fence seq_cst"), "fence kept:\n{text}");
    assert!(text.contains("call void @sink()"), "call kept:\n{text}");
    Ok(())
}

/// LLVM 22.1.4 `opt -passes=instsimplify -S` oracle for
/// `InstSimplifyPass::runImpl` on an ordered atomic load from a constant
/// global. After replacing the load's use, the shared deletion predicate
/// allows erasing the unused load. This fixture has no upstream file counterpart.
#[test]
fn instsimplify_terminates_on_ordered_atomic_load_from_constant() -> Result<(), IrError> {
    let mut module = module_new!("is-atomic")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let g = key
        .globals()
        .add_global_constant("g", i32_ty.const_int(7_i32))?;
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let gp = PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(
        m.resolve(g)?.as_global_constant_ptr().as_erased(),
    )?;
    let s = b
        .load_from(gp)
        .atomic(AtomicOrdering::Monotonic)
        .sync_scope(SyncScope::System)
        .align(Align::new(4)?)
        .int::<i32>("s")?;
    b.ret(s)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let reverified = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?.verify()?;
    let text = format!("{reverified}");

    assert!(
        !text.contains("load atomic i32"),
        "unused constant-global load removed:\n{text}"
    );
    assert!(
        text.contains("ret i32 7"),
        "use folded to constant:\n{text}"
    );
    Ok(())
}

/// Mirrors the conservative core of `llvm::simplifyInstruction` on a
/// `PHINode` (`InstructionSimplify.cpp::simplifyPHINode`): a phi whose
/// incoming values are all one value `v` *is* `v`. Diamond CFG where both
/// edges bring the same non-constant `%c` (a function parameter, so the
/// existing constant `fold_phi` cannot fire) — only `uniform_phi_value`
/// folds it, replacing the phi's uses with `%c` and erasing the phi.
#[test]
fn instsimplify_folds_uniform_phi() -> Result<(), IrError> {
    let mut module = module_new!("is-uniform-join")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let l = m.resolve(f)?.append_basic_block(&mut key, "l")?;
    let r = m.resolve(f)?.append_basic_block(&mut key, "r")?;
    // m(%p: i32): the merge head-phi param carries the joined value.
    let bwp = IrBuilder::new_for::<Dyn>(&mut key);
    let (join, params) = bwp.append_block_with_params(m.resolve(f)?, &[i32_ty.as_type()], "m")?;
    let l_label = l.id();
    let r_label = r.id();
    let join_label = join.id();

    m.resolve(f)?.param(0)?.set_name(&mut key, "c")?;
    let c: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    // entry: cond_br -> l, r
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let cond = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, c, 0_i32, "cond")?;
    b.cond_br(cond, l_label, r_label)?;
    // l: br m(%c)
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(l)?;
    b.br_with_args(join_label, &[c.as_erased()])?;
    // r: br m(%c)
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(r)?;
    b.br_with_args(join_label, &[c.as_erased()])?;
    // m: ret %p (the head-phi param merges %c down both edges -> uniform)
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(join)?;
    let p: IntValue<'_, i32, _> = params[0].try_into()?;
    b.ret(p)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let reverified = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?.verify()?;
    let text = format!("{reverified}");

    // Match the instruction form, not the bare word (the module id could
    // otherwise false-match).
    assert!(
        !text.contains("= phi"),
        "uniform phi must fold away:\n{text}"
    );
    assert!(
        text.contains("ret i32 %c"),
        "return must use %c directly:\n{text}"
    );
    Ok(())
}

/// Braun-style trivial loop phi: `%p = phi [ %v0, %entry ], [ %p, %loop ]`.
/// The only non-self incoming is `%v0`, so the phi IS `%v0`
/// (`simplifyPHINode`'s self-reference tolerance). Folding replaces every
/// use — including the loop body's — with `%v0` and, because the RAUW also
/// rewires the self-referential incoming, the phi is left use-less and
/// erased.
#[test]
fn instsimplify_folds_self_referential_uniform_phi() -> Result<(), IrError> {
    let mut module = module_new!("is-selfref-loop")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    // loop(%p: i32): the loop-header head-phi param is the loop-carried value.
    let bwp = IrBuilder::new_for::<Dyn>(&mut key);
    let (loop_bb, params) =
        bwp.append_block_with_params(m.resolve(f)?, &[i32_ty.as_type()], "loop")?;
    let exit = m.resolve(f)?.append_basic_block(&mut key, "exit")?;
    let loop_label = loop_bb.id();
    let exit_label = exit.id();

    m.resolve(f)?.param(0)?.set_name(&mut key, "v0")?;
    let v0: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    // entry: br loop(%v0)
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    b.br_with_args(loop_label, &[v0.as_erased()])?;
    // loop: body; cond_br exit / loop(%p). The self-edge carries the loop
    // param itself back, reproducing `[ %v0, %entry ], [ %p, %loop ]`.
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(loop_bb)?;
    let p: IntValue<'_, i32, _> = params[0].try_into()?;
    let cond = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, p, 0_i32, "cond")?;
    b.cond_br_with_args(cond, exit_label, &[], loop_label, &[params[0]])?;
    // exit: ret %p (the loop param dominates exit)
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(exit)?;
    b.ret(p)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let reverified = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?.verify()?;
    let text = format!("{reverified}");

    assert!(
        !text.contains("= phi"),
        "self-ref phi must fold away:\n{text}"
    );
    assert!(
        text.contains("icmp eq i32 %v0"),
        "loop body must use %v0 directly:\n{text}"
    );
    assert!(
        text.contains("ret i32 %v0"),
        "exit must return %v0:\n{text}"
    );
    Ok(())
}

/// Negative pin (guards against over-folding): a phi with two genuinely
/// different incomings (`%a` vs `%b`) is not uniform and must survive.
#[test]
fn instsimplify_keeps_non_uniform_phi() -> Result<(), IrError> {
    let mut module = module_new!("is-nonuniform-join")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let l = m.resolve(f)?.append_basic_block(&mut key, "l")?;
    let r = m.resolve(f)?.append_basic_block(&mut key, "r")?;
    // m(%p: i32): merge head-phi param.
    let bwp = IrBuilder::new_for::<Dyn>(&mut key);
    let (join, params) = bwp.append_block_with_params(m.resolve(f)?, &[i32_ty.as_type()], "m")?;
    let l_label = l.id();
    let r_label = r.id();
    let join_label = join.id();

    m.resolve(f)?.param(0)?.set_name(&mut key, "a")?;
    m.resolve(f)?.param(1)?.set_name(&mut key, "b")?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let bparam: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;

    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let cond = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "cond")?;
    b.cond_br(cond, l_label, r_label)?;
    // l: br m(%a)
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(l)?;
    b.br_with_args(join_label, &[a.as_erased()])?;
    // r: br m(%b)
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(r)?;
    b.br_with_args(join_label, &[bparam.as_erased()])?;
    // m: ret %p -- distinct incomings %a / %b keep the phi non-uniform.
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(join)?;
    let p: IntValue<'_, i32, _> = params[0].try_into()?;
    b.ret(p)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let reverified = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?.verify()?;
    let text = format!("{reverified}");

    assert!(
        text.contains("phi i32 [ %a, %l ], [ %b, %r ]"),
        "non-uniform phi must survive:\n{text}"
    );
    Ok(())
}

/// Cascade lock (like `instsimplify_user_cascade_folds_dependent_add_chain`,
/// but seeded by a phi fold): `%p = phi [ 3, %l ], [ 3, %r ]; %q = add %p, 4;
/// ret %q`. The phi folds to `3` through `replace_all_uses`, which re-queues
/// its former user `%q`; `%q` then folds to `7`. A fold that bypassed the
/// worklist RAUW would leave `%q = add i32 3, 4`. (Constant-uniform incomings
/// mean the existing `fold_phi` also handles this phi — both paths go through
/// `replace_all_uses`, so this locks the cascade either way.)
#[test]
fn uniform_phi_fold_cascades_to_users() -> Result<(), IrError> {
    let mut module = module_new!("is-cascade")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let l = m.resolve(f)?.append_basic_block(&mut key, "l")?;
    let r = m.resolve(f)?.append_basic_block(&mut key, "r")?;
    // m(%p: i32): merge head-phi param; constant 3 down both edges -> uniform.
    let bwp = IrBuilder::new_for::<Dyn>(&mut key);
    let (join, params) = bwp.append_block_with_params(m.resolve(f)?, &[i32_ty.as_type()], "m")?;
    let l_label = l.id();
    let r_label = r.id();
    let join_label = join.id();

    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let cond = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, x, 0_i32, "cond")?;
    b.cond_br(cond, l_label, r_label)?;
    // l: br m(3)
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(l)?;
    b.br_with_args(join_label, &[i32_ty.const_int(3_i32).as_erased()])?;
    // r: br m(3)
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(r)?;
    b.br_with_args(join_label, &[i32_ty.const_int(3_i32).as_erased()])?;
    // m: %q = add %p, 4 ; ret %q -- the user reads the head-phi param.
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(join)?;
    let p: IntValue<'_, i32, _> = params[0].try_into()?;
    let q = b.int_add::<i32, _, _, _>(p, 4_i32, "q")?;
    b.ret(q)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let reverified = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?.verify()?;
    let text = format!("{reverified}");

    assert!(
        text.contains("ret i32 7"),
        "cascade must reach ret i32 7:\n{text}"
    );
    assert!(!text.contains("= phi"), "phi must fold away:\n{text}");
    assert!(
        !text.contains("add"),
        "add must be re-simplified, not left as add i32 3, 4:\n{text}"
    );
    Ok(())
}

/// An unreachable block is left exactly as written.
///
/// Ports `InstSimplifyPass.cpp::runImpl`'s first statement,
/// `if (!SQ.DT->isReachableFromEntry(&BB)) continue;`, and the comment above
/// it: "Unreachable code can take on strange forms that we are not prepared to
/// handle. For example, an instruction may have itself as an operand."
///
/// **No upstream `.ll` fixture pins this arm.** Derived from
/// `grep -rln "unreachable" orig_cpp/.../llvm/test/Transforms/InstSimplify/*.ll`
/// at this commit: it matches `compare.ll`, `insertelement.ll`,
/// `invalid-load-operand-infinite-loop.ll` and `known-non-zero.ll`, and none of
/// the four is about the skip — the third is a `-passes=jump-threading` test
/// and the others use `unreachable` only as a terminator in reachable code. So
/// the routine is the anchor (D11), and this is llvmkit-specific.
///
/// This is also the test the gap did not have: before the gate, llvmkit folded
/// in dead code and no InstSimplify test looked at an unreachable block at all
/// — the divergence was recorded (former entry 46) rather than caught.
#[test]
fn instsimplify_leaves_unreachable_blocks_alone() -> Result<(), IrError> {
    let mut module = module_new!("instsimplify-unreachable")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    // Nothing branches to `dead`, so it is not reachable from the entry block.
    let dead = m.resolve(f)?.append_basic_block(&mut key, "dead")?;

    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    b.ret(i32_ty.const_int(1_u32))?;

    // The same foldable `add` the reachable-block test above folds to 42.
    let d = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(dead)?;
    let sum =
        d.int_add::<i32, _, _, _>(i32_ty.const_int(40_u32), i32_ty.const_int(2_u32), "sum")?;
    d.ret(sum)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let unverified = run_function_pass(InstSimplifyPass, verified, f, &mut analyses)?;
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    assert!(
        text.contains("%sum = add i32 40, 2"),
        "the unreachable block's add was folded:\n{text}"
    );
    assert!(text.contains("ret i32 %sum"), "{text}");
    Ok(())
}
