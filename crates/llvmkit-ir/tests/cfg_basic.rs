//! Shared CFG query coverage.
//!
//! Every test cites its upstream source per Doctrine D11.

use llvmkit_ir::{
    BlockId, Dyn, FunctionCfg, IntValue, IrBuilder, IrError, Linkage, ModuleBrand, PointerValue,
    ReturnMarker, module_new,
};

fn assert_successors<'ctx, R, B: ModuleBrand>(
    cfg: &FunctionCfg<'ctx, B>,
    from: BlockId<R, B>,
    expected: &[BlockId<Dyn, B>],
) where
    R: ReturnMarker,
{
    let got: Vec<_> = cfg.successors(from).collect();
    assert_eq!(got, expected);
}

fn assert_predecessors<'ctx, R, B: ModuleBrand>(
    cfg: &FunctionCfg<'ctx, B>,
    block: BlockId<R, B>,
    expected: &[BlockId<Dyn, B>],
) where
    R: ReturnMarker,
{
    let got: Vec<_> = cfg.predecessors(block).collect();
    assert_eq!(got, expected);
}

/// Mirrors `IR/CFG.h` `successors` / `predecessors` over a `BranchInst`
/// and `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, CreateCondBr)`.
#[test]
fn unconditional_branch_cfg_edges() -> Result<(), IrError> {
    let mut module = module_new!("cfg_br")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let exit = m.resolve(f)?.append_basic_block(&mut key, "exit")?;
    let entry_label = entry.id();
    let exit_label = exit.id();

    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(exit)?
        .ret_void()?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .br(exit_label)?;

    let cfg = FunctionCfg::new(m.resolve(f)?.as_dyn())?;
    assert_successors(&cfg, entry_label, &[exit_label]);
    assert_predecessors(&cfg, exit_label, &[entry_label]);
    assert_eq!(cfg.edges().collect::<Vec<_>>().len(), 1);
    Ok(())
}

/// Mirrors `IR/CFG.h` successor iteration preserving duplicate `br` edges
/// and `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, CreateCondBr)`.
#[test]
fn conditional_branch_preserves_duplicate_edges() -> Result<(), IrError> {
    let mut module = module_new!("cfg_condbr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [bool_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let target = m.resolve(f)?.append_basic_block(&mut key, "target")?;
    let entry_label = entry.id();
    let target_label = target.id();

    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(target)?
        .ret_void()?;
    let cond: IntValue<'_, bool, _> = m.resolve(f)?.param(0)?.try_into()?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .cond_br(cond, target_label, target_label)?;

    let cfg = FunctionCfg::new(m.resolve(f)?.as_dyn())?;
    assert_successors(&cfg, entry_label, &[target_label, target_label]);
    assert_predecessors(&cfg, target_label, &[entry_label, entry_label]);
    Ok(())
}

/// Mirrors `IR/CFG.h` successor iteration for `SwitchInst` and
/// `IR/Instructions.h` `SwitchInst::case_*` destination semantics.
#[test]
fn switch_cfg_edges_include_default_then_cases() -> Result<(), IrError> {
    let mut module = module_new!("cfg_switch")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [i8_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let default_bb = m.resolve(f)?.append_basic_block(&mut key, "default")?;
    let case0 = m.resolve(f)?.append_basic_block(&mut key, "case0")?;
    let case1 = m.resolve(f)?.append_basic_block(&mut key, "case1")?;
    let entry_label = entry.id();
    let default_label = default_bb.id();
    let case0_label = case0.id();
    let case1_label = case1.id();
    for bb in [default_bb, case0, case1] {
        IrBuilder::new_for::<Dyn>(&mut key)
            .position_at_end(bb)?
            .ret_void()?;
    }

    let val: IntValue<'_, i8, _> = m.resolve(f)?.param(0)?.try_into()?;
    let (_sealed, switch) = IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .switch_dyn(val, default_label, "")?;
    let _closed = switch
        .add_case(i8_ty.const_int(0_i8), case0_label)?
        .add_case(i8_ty.const_int(1_i8), case1_label)?
        .finish();

    let cfg = FunctionCfg::new(m.resolve(f)?.as_dyn())?;
    assert_successors(
        &cfg,
        entry_label,
        &[default_label, case0_label, case1_label],
    );
    assert_predecessors(&cfg, default_label, &[entry_label]);
    assert_predecessors(&cfg, case0_label, &[entry_label]);
    assert_predecessors(&cfg, case1_label, &[entry_label]);
    Ok(())
}

/// Mirrors `IR/CFG.h` successor iteration for `IndirectBrInst` and
/// `IR/Instructions.h` `IndirectBrInst::destinations` semantics.
#[test]
fn indirectbr_cfg_edges_are_listed_destinations() -> Result<(), IrError> {
    let mut module = module_new!("cfg_indirectbr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let bb1 = m.resolve(f)?.append_basic_block(&mut key, "bb1")?;
    let bb2 = m.resolve(f)?.append_basic_block(&mut key, "bb2")?;
    let entry_label = entry.id();
    let bb1_label = bb1.id();
    let bb2_label = bb2.id();
    for bb in [bb1, bb2] {
        IrBuilder::new_for::<Dyn>(&mut key)
            .position_at_end(bb)?
            .ret_void()?;
    }

    let addr: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let (_sealed, ibr) = IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .indirectbr(addr, "")?;
    let _closed = ibr
        .add_destination(bb1_label)?
        .add_destination(bb2_label)?
        .finish();

    let cfg = FunctionCfg::new(m.resolve(f)?.as_dyn())?;
    assert_successors(&cfg, entry_label, &[bb1_label, bb2_label]);
    assert_predecessors(&cfg, bb1_label, &[entry_label]);
    assert_predecessors(&cfg, bb2_label, &[entry_label]);
    Ok(())
}

/// Mirrors `IR/CFG.h` successor iteration for `InvokeInst` and
/// `llvm/lib/IR/Verifier.cpp` unwind-destination validation.
#[test]
fn invoke_cfg_edges_are_normal_then_unwind() -> Result<(), IrError> {
    let mut module = module_new!("cfg_invoke")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let callee_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let callee = key
        .globals()
        .add_function_dyn("callee", callee_ty, Linkage::External)?;
    let caller_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let normal = m.resolve(caller)?.append_basic_block(&mut key, "normal")?;
    let unwind = m.resolve(caller)?.append_basic_block(&mut key, "unwind")?;
    let entry_label = entry.id();
    let normal_label = normal.id();
    let unwind_label = unwind.id();
    for bb in [normal, unwind] {
        IrBuilder::new_for::<Dyn>(&mut key)
            .position_at_end(bb)?
            .ret_void()?;
    }

    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .invoke_dyn(
            m.resolve(callee)?,
            Vec::<llvmkit_ir::Value<'_, _>>::new(),
            normal_label,
            unwind_label,
            "",
        )?;

    let cfg = FunctionCfg::new(m.resolve(caller)?.as_dyn())?;
    assert_successors(&cfg, entry_label, &[normal_label, unwind_label]);
    assert_predecessors(&cfg, normal_label, &[entry_label]);
    assert_predecessors(&cfg, unwind_label, &[entry_label]);
    Ok(())
}

/// Mirrors `IR/CFG.h` successor iteration for `CallBrInst` and
/// `test/Assembler/callbr.ll` fallthrough-plus-indirect destination order.
#[test]
fn callbr_cfg_edges_are_default_then_indirect_dests() -> Result<(), IrError> {
    let mut module = module_new!("cfg_callbr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let callee_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let callee = key
        .globals()
        .add_function_dyn("callee", callee_ty, Linkage::External)?;
    let caller_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let dflt = m.resolve(caller)?.append_basic_block(&mut key, "default")?;
    let indirect = m
        .resolve(caller)?
        .append_basic_block(&mut key, "indirect")?;
    let entry_label = entry.id();
    let dflt_label = dflt.id();
    let indirect_label = indirect.id();
    for bb in [dflt, indirect] {
        IrBuilder::new_for::<Dyn>(&mut key)
            .position_at_end(bb)?
            .ret_void()?;
    }

    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .callbr(
            callee,
            Vec::<llvmkit_ir::Value<'_, _>>::new(),
            dflt_label,
            [indirect_label],
            "",
        )?;

    let cfg = FunctionCfg::new(m.resolve(caller)?.as_dyn())?;
    assert_successors(&cfg, entry_label, &[dflt_label, indirect_label]);
    assert_predecessors(&cfg, dflt_label, &[entry_label]);
    assert_predecessors(&cfg, indirect_label, &[entry_label]);
    Ok(())
}

/// Mirrors `IR/CFG.h` successor iteration for `CatchReturnInst` and
/// `IR/Instructions.h` `CatchReturnInst::getSuccessor` semantics.
#[test]
fn catchret_cfg_edge_is_target_block() -> Result<(), IrError> {
    let mut module = module_new!("cfg_catchret")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let cs_block = m.resolve(f)?.append_basic_block(&mut key, "cs")?;
    let cp_block = m.resolve(f)?.append_basic_block(&mut key, "cp")?;
    let ret_block = m.resolve(f)?.append_basic_block(&mut key, "ret")?;
    let cs_label = cs_block.id();
    let cp_label = cp_block.id();
    let ret_label = ret_block.id();
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(ret_block)?
        .ret_void()?;

    let (_sealed, cs) = IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(cs_block)?
        .catch_switch_within_none_to_caller("cs")?;
    let cs_closed = cs.add_handler(cp_label)?.finish();
    let b_cp = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(cp_block)?;
    let cp = b_cp.catch_pad(
        cs_closed.to_erased(),
        Vec::<llvmkit_ir::Value<'_, _>>::new(),
        "cp",
    )?;
    b_cp.catch_ret(cp.to_erased(), ret_label, "")?;

    let cfg = FunctionCfg::new(m.resolve(f)?.as_dyn())?;
    assert_successors(&cfg, cs_label, &[cp_label]);
    assert_successors(&cfg, cp_label, &[ret_label]);
    assert_predecessors(&cfg, ret_label, &[cp_label]);
    Ok(())
}

/// Mirrors `IR/CFG.h` successor iteration for `CleanupReturnInst` and
/// `llvm/lib/IR/Verifier.cpp` cleanupret unwind-destination validation.
#[test]
fn cleanupret_cfg_edge_is_optional_unwind_dest() -> Result<(), IrError> {
    let mut module = module_new!("cfg_cleanupret")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let unwind = m.resolve(f)?.append_basic_block(&mut key, "unwind")?;
    let entry_label = entry.id();
    let unwind_label = unwind.id();
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(unwind)?
        .ret_void()?;

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let cp = b.cleanup_pad_within_none(Vec::<llvmkit_ir::Value<'_, _>>::new(), "cp")?;
    b.cleanup_ret(cp.to_erased(), unwind_label, "")?;

    let cfg = FunctionCfg::new(m.resolve(f)?.as_dyn())?;
    assert_successors(&cfg, entry_label, &[unwind_label]);
    assert_predecessors(&cfg, unwind_label, &[entry_label]);
    Ok(())
}

/// Mirrors `IR/CFG.h` successor iteration for `CatchSwitchInst` and
/// `IR/Instructions.h` handler-plus-unwind destination semantics.
#[test]
fn catchswitch_cfg_edges_are_handlers_then_unwind_dest() -> Result<(), IrError> {
    let mut module = module_new!("cfg_catchswitch")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let handler0 = m.resolve(f)?.append_basic_block(&mut key, "handler0")?;
    let handler1 = m.resolve(f)?.append_basic_block(&mut key, "handler1")?;
    let unwind = m.resolve(f)?.append_basic_block(&mut key, "unwind")?;
    let entry_label = entry.id();
    let handler0_label = handler0.id();
    let handler1_label = handler1.id();
    let unwind_label = unwind.id();
    for bb in [handler0, handler1, unwind] {
        IrBuilder::new_for::<Dyn>(&mut key)
            .position_at_end(bb)?
            .ret_void()?;
    }

    let (_sealed, cs) = IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .catch_switch_within_none(unwind_label, "cs")?;
    let _closed = cs
        .add_handler(handler0_label)?
        .add_handler(handler1_label)?
        .finish();

    let cfg = FunctionCfg::new(m.resolve(f)?.as_dyn())?;
    assert_successors(
        &cfg,
        entry_label,
        &[handler0_label, handler1_label, unwind_label],
    );
    assert_predecessors(&cfg, handler0_label, &[entry_label]);
    assert_predecessors(&cfg, handler1_label, &[entry_label]);
    assert_predecessors(&cfg, unwind_label, &[entry_label]);
    Ok(())
}

/// `predecessors(BB)` is a **use-list** view, not the transpose of a successor
/// walk. `PredIterator` (`llvm/IR/CFG.h`) reads `BB->user_begin()`, and
/// `Use::addToList` head-inserts, so the list reads newest-first — reverse
/// order of terminator creation. Every upstream consumer sees that order:
/// `AssemblyWriter::printBasicBlock`'s `; preds = …` comment, the verifier,
/// and the dominator-tree builder.
///
/// `FunctionCfg::new` used to build its predecessor map by walking
/// `basic_blocks()` and pushing each block onto its successors' lists, which
/// answers in **block** order. The two agree on every shape the rest of this
/// file writes — one predecessor, or two identical ones — which is why nothing
/// caught it; a merge block with two *distinct* predecessors separates them.
///
/// Anchored on the routine: no `test/` fixture or upstream unit test pins
/// predecessor order directly. The second assertion is the internal law that
/// makes the printer and the analysis one answer — `; preds = %b, %a` is what
/// `AsmWriter` emits for this function, and it is the same list.
#[test]
fn predecessors_are_in_use_list_order_not_block_order() -> Result<(), IrError> {
    let mut module = module_new!("cfg_pred_order")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [bool_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let a = m.resolve(f)?.append_basic_block(&mut key, "a")?;
    let b = m.resolve(f)?.append_basic_block(&mut key, "b")?;
    let merge = m.resolve(f)?.append_basic_block(&mut key, "merge")?;
    let a_label = a.id();
    let b_label = b.id();
    let merge_label = merge.id();

    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(merge)?
        .ret_void()?;
    // `a`'s branch registers its use of `merge` first, `b`'s second, so the
    // head-inserted use list reads `b`, then `a`.
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(a)?
        .br(merge_label)?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(b)?
        .br(merge_label)?;
    let cond: IntValue<'_, bool, _> = m.resolve(f)?.param(0)?.try_into()?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .cond_br(cond, a_label, b_label)?;

    let cfg = FunctionCfg::new(m.resolve(f)?.as_dyn())?;
    assert_predecessors(&cfg, merge_label, &[b_label, a_label]);

    // The printer reads the same use list; the comment and the analysis must
    // not be able to disagree.
    let printed = format!("{m}");
    assert!(printed.contains("; preds = %b, %a"), "{printed}");
    Ok(())
}
