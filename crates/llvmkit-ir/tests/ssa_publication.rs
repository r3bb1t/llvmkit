//! Admission and publication regressions specific to llvmkit's owned SSA state.

use llvmkit_ir::{
    Analyses, CfgBlockPlacement, CfgEdgeTarget, CfgEditPlan, CfgTerminator, DynBrand,
    FunctionPhases, IrError, IrResult, Linkage, Module, PatchBody, PhiIncoming, PhiIncomingValue,
    PhiInsertion, SsaBuilder, SsaState, iterative_function, iterative_patch, run_function_pass,
};

/// llvmkit-specific checks before BasicBlock::Create and
/// SSAUpdater::Initialize. DynBrand admits independent runtime owners.
#[test]
fn foreign_variable_types_and_bad_block_names_preserve_the_session() -> IrResult<()> {
    let other = Module::dynamic("other")?;
    let mut module = Module::dynamic("local")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();
    let mut state = SsaState::for_function(ir, ir.resolve(f)?)?;
    let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
    let int = other.custom_width_int_type(17)?;
    let float = other
        .half_type()
        .as_type()
        .try_into()
        .expect("floating-point type");
    let pointer = other.ptr_type_in::<0>();
    assert!(matches!(
        b.declare_int_var_dyn(int, "x"),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        b.declare_int_var_dyn_poison(int, "x"),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        b.declare_float_var_dyn(float, "x"),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        b.declare_float_var_dyn_poison(float, "x"),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        b.declare_pointer_var_in_addrspace(pointer, "x"),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        b.declare_pointer_var_in_addrspace_poison(pointer, "x"),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        b.create_block("bad\0name"),
        Err(llvmkit_ir::NamedPublicationError::ContainsNul(_))
    ));
    assert!(
        ir.resolve(f)?
            .entry_block()
            .expect("coherent function body")
            .is_none()
    );
    let entry = b.create_block("entry")?;
    b.switch_to_block(entry)?;
    b.ret_void()?;
    b.finish()?;
    module.verify().map(|_| ())
}

/// llvmkit-specific. Unlike LLVM's SSAUpdater::GetValueAtEndOfBlock,
/// a builder can restore a snapshot taken before a declaration or block.
#[test]
fn restored_state_rejects_abandoned_declarations_and_blocks() -> IrResult<()> {
    let mut module = Module::dynamic("snapshot")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();
    let mut state = SsaState::for_function(ir, ir.resolve(f)?)?;
    let entry =
        SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?.create_block("entry")?;
    let mut restored = state.clone();
    let (x, block) = {
        let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
        (b.declare_int_var::<i32, _>("x"), b.create_block("new")?)
    };
    let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut restored)?;
    b.switch_to_block(entry)?;
    let y = b.declare_int_var::<i32, _>("y");
    b.def_int_var(y, 1_i32)?;
    assert!(matches!(
        b.def_int_var(x, 2_i32),
        Err(IrError::SsaForeignVariable)
    ));
    assert!(matches!(b.use_int_var(x), Err(IrError::SsaForeignVariable)));
    assert!(matches!(b.br(block), Err(IrError::SsaForeignBlock)));
    assert_eq!(
        b.use_int_var(y)?.as_erased(),
        ir.i32_type().const_int(1).as_erased()
    );
    Ok(())
}

/// llvmkit-specific. LLVM's SSAUpdater::GetValueInMiddleOfBlock can
/// simplify and erase a PHI. A prior snapshot must not reissue its ID.
#[test]
fn restored_state_rejects_a_retired_incomplete_phi() -> IrResult<()> {
    let mut module = Module::dynamic("retired")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();
    let mut state = SsaState::for_function(ir, ir.resolve(f)?)?;
    let (next, x, phi) = {
        let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
        let entry = b.create_block("entry")?;
        let next = b.create_block("next")?;
        let x = b.declare_int_var::<i32, _>("x");
        b.switch_to_block(entry)?;
        b.def_int_var(x, 1_i32)?;
        b.br(next)?;
        b.switch_to_block(next)?;
        (next, x, b.use_int_var(x)?.id())
    };
    let mut restored = state.clone();
    SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?.seal_block(next)?;
    assert!(ir.try_view(phi).is_none());
    let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut restored)?;
    b.switch_to_block(next)?;
    assert!(matches!(b.use_int_var(x), Err(IrError::ErasedValueId)));
    assert!(matches!(b.seal_block(next), Err(IrError::ErasedValueId)));
    Ok(())
}

/// llvmkit-specific admission before SSAUpdater::AddAvailableValue.
/// Mirrors the cross-function restriction in VerifierTest.CrossFunctionRef.
#[test]
fn ssa_definitions_require_a_local_or_global_definition() -> IrResult<()> {
    let mut module = Module::dynamic("definitions")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();
    let g = key
        .globals()
        .add_typed_function::<(), (i32,), _>("g", Linkage::External)?;
    let (foreign,) = ir.resolve(g)?.params();
    let mut state = SsaState::for_function(ir, ir.resolve(f)?)?;
    let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
    let entry = b.create_block("entry")?;
    let x = b.declare_int_var::<i32, _>("x");
    b.switch_to_block(entry)?;
    b.def_int_var(x, 1_i32)?;
    assert!(matches!(b.def_int_var(x, foreign), Err(IrError::Block(_))));
    assert_eq!(
        b.use_int_var(x)?.as_erased(),
        ir.i32_type().const_int(1).as_erased()
    );
    b.ret_void()?;
    b.finish()?;
    module.verify().map(|_| ())
}

/// llvmkit-specific refusal before BasicBlock::Create and PHINode::Create.
/// The rejected name follows a colliding name in each batch.
#[test]
fn invalid_local_names_leave_cfg_and_phi_batches_untouched() -> IrResult<()> {
    let mut module = Module::dynamic("plan")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();
    let mut state = SsaState::for_function(ir, ir.resolve(f)?)?;
    let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
    let entry = b.create_block("entry")?;
    let exit = b.create_block("exit")?;
    b.switch_to_block(entry)?;
    b.br(exit)?;
    b.switch_to_block(exit)?;
    b.ret_void()?;
    b.finish()?;
    let verified = module.verify()?;
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let exit = function
                .basic_blocks()
                .expect("coherent function body")
                .last()
                .unwrap()
                .id();
            let mut plan = CfgEditPlan::new()?;
            for name in ["entry", "bad\0name"] {
                let pending = plan.reserve_block(CfgBlockPlacement::End, name);
                plan.terminate_block(
                    pending,
                    CfgTerminator::Branch(CfgEdgeTarget::Existing {
                        block: exit,
                        incoming: vec![],
                    }),
                )?;
            }
            assert!(matches!(
                editor.apply_cfg_edit(plan),
                Err(IrError::InvalidValueName { .. })
            ));
            assert!(!editor.is_dirty());
            assert_eq!(editor.pending_cfg_updates().len(), 0);
            assert_eq!(
                function
                    .basic_blocks()
                    .expect("coherent function body")
                    .len(),
                2
            );
            Ok(())
        })
    });
    let verified = run_function_pass(pass, verified, f.as_dyn(), &mut Analyses::new())?.verify()?;
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let function = editor.function();
                let entry = function
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .id();
                let exit = function
                    .basic_blocks()
                    .expect("coherent function body")
                    .last()
                    .unwrap()
                    .id();
                let value = editor.module().i32_type().const_int(1).as_erased();
                let phi = |name| {
                    PhiInsertion::new(
                        exit,
                        value.ty(),
                        name,
                        vec![PhiIncoming::new(
                            PhiIncomingValue::ExistingValue(value.id()),
                            entry,
                        )],
                    )
                };
                assert!(matches!(
                    editor.insert_phi_batch_erased(&[phi("entry"), phi("bad\0name")]),
                    Err(IrError::InvalidValueName { .. })
                ));
                assert!(!value.has_uses()?);
                assert!(!editor.is_dirty());
                let inserted = editor.insert_phi_batch_erased(&[phi("entry"), phi("entry")])?;
                let names: Vec<_> = inserted
                    .iter()
                    .map(|&id| Ok(editor.module().resolve(id)?.name()))
                    .collect::<IrResult<_>>()?;
                assert_eq!(names, [Some("entry1".into()), Some("entry2".into())]);
                Ok(())
            })
        },
    );
    run_function_pass(pass, verified, f.as_dyn(), &mut Analyses::new())?
        .verify()
        .map(|_| ())
}

/// llvmkit-specific. SSAUpdaterTraits::FindPredecessorBlocks in
/// llvm/lib/Transforms/Utils/SSAUpdater.cpp reads current predecessors.
/// Restoring an older builder must not eliminate a PHI from an incomplete
/// predecessor list or retire an ID that the current state still needs.
#[test]
fn older_predecessors_cannot_simplify_a_pending_phi() -> IrResult<()> {
    let mut module = Module::dynamic("ssa-predecessors")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();
    let mut state = SsaState::for_function(ir, ir.resolve(f)?)?;
    let (other, join, x, phi) = {
        let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
        let entry = b.create_block("entry")?;
        let other = b.create_block("other")?;
        let join = b.create_block("join")?;
        let x = b.declare_int_var::<i32, _>("x");
        b.switch_to_block(entry)?;
        b.def_int_var(x, 1_i32)?;
        b.br(join)?;
        b.switch_to_block(join)?;
        let phi = b.use_int_var(x)?.id();
        b.ret_void()?;
        (other, join, x, phi)
    };
    let mut restored = state.clone();
    {
        let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
        b.switch_to_block(other)?;
        b.def_int_var(x, 2_i32)?;
        b.br(join)?;
    }
    let before = format!("{ir}");
    {
        let mut stale = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut restored)?;
        for _ in 0..2 {
            assert!(matches!(
                stale.seal_block(join),
                Err(IrError::SsaPredecessorsChanged)
            ));
        }
    }
    assert!(ir.try_view(phi).is_some());
    assert_eq!(format!("{ir}"), before);
    let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
    b.seal_block(join)?;
    b.finish()?;
    assert!(ir.try_view(phi).is_some());
    module.verify().map(|_| ())
}

/// llvmkit-specific. LLVM's pred_iterator preserves both arms reaching
/// the same label. A resumed builder must retain both edges, including when
/// the actual predecessor use list is in reverse publication order.
#[test]
fn resumed_predecessors_keep_duplicate_branch_edges() -> IrResult<()> {
    let mut module = Module::dynamic("ssa-duplicates")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();
    let mut state = SsaState::for_function(ir, ir.resolve(f)?)?;
    let (join, x) = {
        let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
        let entry = b.create_block("entry")?;
        let other = b.create_block("other")?;
        let join = b.create_block("join")?;
        let x = b.declare_int_var::<i32, _>("x");
        b.switch_to_block(entry)?;
        b.def_int_var(x, 1_i32)?;
        b.cond_br(true, join, join)?;
        b.switch_to_block(other)?;
        b.def_int_var(x, 2_i32)?;
        b.br(join)?;
        (join, x)
    };
    let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
    b.switch_to_block(join)?;
    b.seal_block(join)?;
    let phi = b.use_int_var(x)?.id();
    b.ret_void()?;
    // Visit enough blocks in one loan to spill the small validation cache.
    for name in ["spare", "last"] {
        let block = b.create_block(name)?;
        b.switch_to_block(block)?;
        b.unreachable()?;
    }
    b.finish()?;
    assert!(ir.try_view(phi).is_some());

    // Use-list order is independent of the saved edge log. Reverse all three
    // edges, then check every filled block under a fresh loan.
    ir.resolve(join.id())?
        .to_erased()
        .sort_use_list(&mut key, &[2, 1, 0])
        .expect("three predecessor uses");
    SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?.finish()?;
    assert!(ir.try_view(phi).is_some());
    module.verify().map(|_| ())
}

/// llvmkit-specific. BasicBlock::splice (llvm/lib/IR/BasicBlock.cpp)
/// can move a return without changing any predecessor edges. A resumed
/// builder must check BasicBlock::getTerminator before trusting filled state.
#[test]
fn resumed_finish_rechecks_a_spliced_return() -> IrResult<()> {
    let mut module = Module::dynamic("ssa-splice")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();
    let mut state = SsaState::for_function(ir, ir.resolve(f)?)?;
    let entry = {
        let mut builder = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
        let entry = builder.create_block("entry")?;
        builder.switch_to_block(entry)?;
        builder.ret_void()?;
        builder.finish()?;
        entry
    };
    let other = ir.resolve(f)?.append_basic_block(&mut key, "other")?;
    ir.resolve(f)?
        .entry_block()
        .expect("coherent function body")
        .expect("entry")
        .splice_into(&mut key, other)?;
    let before = format!("{ir}");
    assert!(matches!(
        SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?.finish(),
        Err(IrError::SsaUnfilledBlock { block }) if block == "entry"
    ));
    assert_eq!(format!("{ir}"), before);
    llvmkit_ir::IrBuilder::new_for::<()>(&mut key)
        .position_at_end_dyn(entry.id())?
        .ret_void()?;
    SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?.finish()?;
    module.verify().map(|_| ())
}
