//! Typed control-flow edge bundle (`BlockCall`) + typed branch builders.
//!
//! `append_block_typed` stamps a block with a `FunctionParamList` schema and
//! hands back typed head-phi handles; `label.call(args)` (or `block.call(args)`)
//! bundles that typed target with block-arguments checked against the schema at
//! *compile* time, and `br_call` / `cond_br_call` consume the bundle
//! — lowering the (already compile-checked) args and seeding the target's
//! leading head-phis. The erased `br_with_args` / `cond_br_with_args`
//! path (parameter-erased `BlockParamsDyn`) is unchanged and still works.

use llvmkit_ir::{
    IntPredicate, IntValue, IrBuilder, IrError, Linkage, PointerValue, Ptr, module_new,
};

/// `br_call(head.call((x,)))` seeds `head`'s leading head-phi with the
/// edge argument: the emitted `br label %head` carries `%x` into the head-phi as
/// `[ %x, %entry ]`, and the module verifies. Exercises the *label* constructor
/// `head.call(..)`.
#[test]
fn build_br_call_seeds_typed_head_phi_and_verifies() -> Result<(), IrError> {
    let mut module = module_new!("block_call_br")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?
        .as_function();
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

    // head(%p: i32): a typed one-i32-parameter block. `params` is the typed
    // `(IntValue<'_, i32>,)` head-phi handle tuple.
    let bwp = IrBuilder::new_for::<i32>(&mut key);
    let (head, (p,)) = bwp.append_block_typed::<(i32,), _, _>(m.resolve(f)?, "head")?;

    // entry: %x = add i32 %a, 1 ; br head(%x)
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let x = b.int_add(a, 1_i32, "x")?;
    // `.call((x,))` is compile-checked against the block's `(i32,)` schema.
    b.br_call(head.call((x,)))?;

    // head: ret %p (the head-phi carrying the branch argument).
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(head)?;
    b.ret(p)?;

    let text = format!("{m}");
    assert!(
        text.contains("br label %head"),
        "expected `br label %head`, got:\n{text}"
    );
    assert!(
        text.contains("phi i32 [ %x, %entry ]"),
        "expected seeded head-phi `phi i32 [ %x, %entry ]`, got:\n{text}"
    );

    module.verify()?;
    Ok(())
}

/// The `block.call(args)` convenience (borrows the block via its label) forms
/// the same edge: a two-parameter typed target seeded from a `(i32, Ptr)` tuple
/// verifies, with both head-phis carrying their edge argument.
#[test]
fn block_call_convenience_two_params_verifies() -> Result<(), IrError> {
    let mut module = module_new!("block_call_two")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32, Ptr), _>("f", Linkage::External)?
        .as_function();
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

    // head(%pi: i32, %pp: ptr): a typed two-parameter block.
    let bwp = IrBuilder::new_for::<i32>(&mut key);
    let (head, (pi, _pp)) = bwp.append_block_typed::<(i32, Ptr), _, _>(m.resolve(f)?, "head")?;

    // entry: br head(%a, %ptr) — seed both head-phis, in schema order.
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let ptr: PointerValue<'_, llvmkit_ir::Space<0>, _> = m.resolve(f)?.param(1)?.try_into()?;
    // `block.call((..))` borrows `head`, so it stays usable below.
    b.br_call(head.call((a, ptr)))?;

    // head: ret %pi.
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(head)?;
    b.ret(pi)?;

    let text = format!("{m}");
    assert!(
        text.contains("phi i32 [ %"),
        "expected an i32 head-phi seeded from entry, got:\n{text}"
    );
    assert!(
        text.contains("phi ptr [ %"),
        "expected a ptr head-phi seeded from entry, got:\n{text}"
    );
    module.verify()?;
    Ok(())
}

/// `cond_br_call` seeds each successor's head-phi from its own edge's
/// arguments: a diamond feeds `%x` to `then(%pt)` and `%y` to `else(%pe)`, both
/// with `entry` as predecessor, so both incomings print and the module verifies.
#[test]
fn build_cond_br_call_two_targets_verify() -> Result<(), IrError> {
    let mut module = module_new!("block_call_condbr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?
        .as_function();
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

    // then(%pt: i32) and else(%pe: i32): two typed one-parameter blocks.
    let bwp = IrBuilder::new_for::<i32>(&mut key);
    let (then_bb, (pt,)) = bwp.append_block_typed::<(i32,), _, _>(m.resolve(f)?, "then")?;
    let (else_bb, (pe,)) = bwp.append_block_typed::<(i32,), _, _>(m.resolve(f)?, "else")?;

    // entry: %x = add %a, 1 ; %y = add %a, 2 ;
    //        br (%a == 0) ? then(%x) : else(%y)
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let x = b.int_add(a, 1_i32, "x")?;
    let y = b.int_add(a, 2_i32, "y")?;
    let cond = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "c")?;
    b.cond_br_call(cond, then_bb.call((x,)), else_bb.call((y,)))?;

    // then: ret %pt ; else: ret %pe.
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(then_bb)?;
    b.ret(pt)?;
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(else_bb)?;
    b.ret(pe)?;

    let text = format!("{m}");
    assert!(
        text.contains("[ %x, %entry ]"),
        "expected then-edge incoming `[ %x, %entry ]`, got:\n{text}"
    );
    assert!(
        text.contains("[ %y, %entry ]"),
        "expected else-edge incoming `[ %y, %entry ]`, got:\n{text}"
    );
    module.verify()?;
    Ok(())
}

/// `cond_br_call` is generic over each edge's schema independently: a
/// `then` edge with a `(i32,)` schema and an `else` edge with the arity-0 `()`
/// schema coexist in one call (`ThenP != ElseP`) and verify.
#[test]
fn build_cond_br_call_distinct_schemas_per_edge() -> Result<(), IrError> {
    let mut module = module_new!("block_call_condbr_mixed")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?
        .as_function();
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

    // then(%pt: i32) is typed `(i32,)`; join() is typed `()` (no head-phis).
    let bwp = IrBuilder::new_for::<i32>(&mut key);
    let (then_bb, (pt,)) = bwp.append_block_typed::<(i32,), _, _>(m.resolve(f)?, "then")?;
    let (join_bb, ()) = bwp.append_block_typed::<(), _, _>(m.resolve(f)?, "join")?;

    // entry: br (%a == 0) ? then(%a) : join()
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let cond = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "c")?;
    b.cond_br_call(cond, then_bb.call((a,)), join_bb.call(()))?;

    // then: ret %pt ; join: ret 0.
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(then_bb)?;
    b.ret(pt)?;
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(join_bb)?;
    b.ret(i32_ty.const_int(0_i32))?;

    let text = format!("{m}");
    assert!(
        text.contains("phi i32 [ %0, %entry ]"),
        "expected then-edge head-phi seeded with the function arg %0, got:\n{text}"
    );
    module.verify()?;
    Ok(())
}

/// Regression: the erased `br_with_args` path (parameter-erased
/// `BlockParamsDyn` block from `append_block_with_params`) is unchanged and
/// still seeds head-phis and verifies, coexisting with the typed `BlockCall`
/// surface.
#[test]
fn erased_build_br_with_args_still_works() -> Result<(), IrError> {
    let mut module = module_new!("block_call_erased")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?
        .as_function();
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

    let bwp = IrBuilder::new_for::<i32>(&mut key);
    let (hdr, params) = bwp.append_block_with_params(m.resolve(f)?, &[i32_ty.as_type()], "hdr")?;
    let hdr_label = hdr.id();

    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let x = b.int_add(a, 1_i32, "x")?;
    b.br_with_args(hdr_label, &[m.resolve(x)?.as_erased()])?;

    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(hdr)?;
    let p: IntValue<'_, i32, _> = params[0].try_into()?;
    b.ret(p)?;

    let text = format!("{m}");
    assert!(
        text.contains("phi i32 [ %x, %entry ]"),
        "expected erased head-phi `phi i32 [ %x, %entry ]`, got:\n{text}"
    );
    module.verify()?;
    Ok(())
}

/// llvmkit-specific. LLVM Instruction::eraseFromParent leaves the containing
/// block alive. Erasing a head PHI must also expire llvmkit's typed block
/// parameter interpretation and any call prepared with it.
#[test]
fn erased_head_phi_retires_typed_block_id_and_call() -> Result<(), IrError> {
    use llvmkit_ir::{
        Analyses, BodyEditor, Dyn, DynBrand, FunctionView, InstructionView, Module,
        inspect_then_patch, run_function_pass,
    };

    let mut module = Module::dynamic("typed-block-retirement")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function()
        .as_dyn();
    let function = ir.resolve(f)?;
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::new_for::<Dyn>(&mut layout);
    let (head, (phi,)) = builder.append_block_typed::<(i32,), _, _>(function, "head")?;
    let typed = head.id();
    let saved_call = head.call((7_i32,));
    builder
        .try_position_at_end(entry)?
        .br_call(head.call((0_i32,)))?;
    IrBuilder::at_end(&mut layout, head)?.ret_void()?;
    assert_eq!(ir.resolve(typed)?.id(), typed);
    let phi = phi.as_erased().id();
    let pass = inspect_then_patch(
        move |_: FunctionView<'_, DynBrand>| Some(phi),
        |editor: &mut BodyEditor<'_, DynBrand>, phi| {
            let view = InstructionView::try_from(editor.module().resolve(phi)?)?;
            let dead = view.as_non_terminator().expect("head PHI");
            editor.erase(&dead)
        },
    );
    let mut output = run_function_pass(pass, module.verify()?, f, &mut Analyses::new())?;
    let mut layout = output.layout_token();
    let ir = layout.module();
    assert!(matches!(
        ir.resolve(typed),
        Err(IrError::RetiredBlockParameters)
    ));
    let erased = typed.as_dyn();
    assert_eq!(ir.resolve(erased)?.id(), erased);

    let function = ir.resolve(f)?;
    let orphan_edge = function.append_basic_block(&mut layout, "retry")?;
    let retry = orphan_edge.id();
    assert!(matches!(
        IrBuilder::at_end(&mut layout, orphan_edge)?.br_call(saved_call),
        Err(IrError::RetiredBlockParameters)
    ));
    let retry = function.basic_block_for_construction(ir, ir.resolve(retry)?.to_erased())?;
    IrBuilder::at_end(&mut layout, retry)?.br(erased)?;
    output.verify()?;
    Ok(())
}

/// llvmkit-specific. IRBuilderBase::CreatePHI can insert a head PHI after
/// ordinary body instructions have been built. This retires a typed empty
/// tuple while keeping the original manual incoming policy.
#[test]
fn typed_empty_parameters_retire_without_adding_automatic_incomings() -> Result<(), IrError> {
    use llvmkit_ir::{
        Analyses, BodyEditor, DynBrand, FunctionView, InstructionView, Module, NoFolder,
        inspect_then_patch, run_function_pass,
    };

    let mut module = Module::dynamic("typed-empty-retirement")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (i32,), _>("f", Linkage::External)?
        .as_function()
        .as_dyn();
    let function = ir.resolve(f)?;
    let input: IntValue<'_, i32, _> = function.param(0)?.try_into()?;
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let predecessor = entry.id();
    let builder = IrBuilder::with_folder(&mut layout, NoFolder);
    let (head, ()) = builder.append_block_typed::<(), _, _>(function, "head")?;
    let typed = head.id();
    let builder = builder.try_position_at_end(head)?;
    builder.int_add::<i32, _, _, _>(input, 1_i32, "ordinary")?;
    assert_eq!(ir.resolve(typed)?.id(), typed);
    let phi = builder.int_phi_dyn(ir.i32_type().as_dyn(), "manual")?;
    let phi = builder.resolve(phi)?.to_erased();
    builder.phi_add_incoming_from_value(phi, ir.i32_type().const_int(9_i32), predecessor)?;
    builder.ret_void()?;
    assert!(matches!(
        ir.resolve(typed),
        Err(IrError::RetiredBlockParameters)
    ));
    IrBuilder::at_end(&mut layout, entry)?.br(typed.as_dyn())?;
    let phi = phi.id();
    let pass = inspect_then_patch(
        move |_: FunctionView<'_, DynBrand>| Some(phi),
        |editor: &mut BodyEditor<'_, DynBrand>, phi| {
            let view = InstructionView::try_from(editor.module().resolve(phi)?)?;
            let dead = view.as_non_terminator().expect("manual PHI");
            editor.erase(&dead)
        },
    );
    let restored = run_function_pass(pass, module.verify()?, f, &mut Analyses::new())?.verify()?;
    assert!(matches!(
        restored.resolve(typed),
        Err(IrError::RetiredBlockParameters)
    ));
    Ok(())
}
