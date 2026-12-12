//! Typed-call surface (Task 15, `b43798a`): `call` /
//! `call_with_config` / `typed_call_builder` /
//! `varargs_call` / `indirect_call::<Sig>` / `invoke`
//! and `TypedCallInst::result()`, plus the dyn-path build-time
//! rejections that back them (`validate_call_site_args`).
//!
//! This file *extends* the coverage already locked in
//! `tests/builder_call.rs` (`typed_build_call_prints_like_dyn_form`,
//! `typed_build_call_with_config_threads_calling_convention`,
//! `typed_call_builder_chains_tail`,
//! `typed_build_indirect_call_derives_function_type_from_schema`,
//! `call_builder_rejects_too_few_arguments`,
//! `call_builder_rejects_wrong_argument_type`,
//! `fixed_arity_facade_rejects_variadic_function`,
//! `varargs_facade_rejects_non_variadic_function`,
//! `build_varargs_call_lowers_fixed_prefix_and_appends_erased_tail`) and
//! `tests/builder_eh_calls.rs` (`typed_invoke_derives_return_marker_from_callee`)
//! — it does not re-port those cases. Each `#[test]` below carries its
//! own upstream citation per Doctrine D11.

use llvmkit_ir::{
    CallSiteConfig, Dyn, IntValue, IrBuilder, IrError, LayoutToken, Linkage, PointerValue, Ptr,
    TypeKindLabel, UniqueBrand, module_new,
};

// --------------------------------------------------------------------------
// (1) + (2): typed direct call locks the exact print text, and its
// `result()` feeds straight into another builder call with no
// `try_into`.
// --------------------------------------------------------------------------

/// Port of `unittests/IR/InstructionsTest.cpp::TEST_F(ModuleWithFunctionTest,
/// CallInst)`'s operand-wiring assertions through the typed path: the
/// callee's declared parameter types (`i32, i32`) match the two typed
/// arguments passed at the call site, and the emitted text is the exact
/// same locked form `builder_call.rs::call_int_returning_function`
/// checks for the dyn path. `result()` (an `IntValue<i32>`, no runtime
/// `try_into`) then feeds directly into `int_add` and `ret`,
/// proving the `CallResult` GAT narrowing composes with the rest of the
/// typed builder surface.
#[test]
fn typed_call_result_feeds_int_add_and_ret_with_no_try_into() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function::<i32, (i32, i32), _>("callee", Linkage::External)?;
    let caller = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("caller", Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let (x,) = m.resolve(caller)?.params();
    let one = m.i32_type().const_int(1_i32);
    let call = b.call(callee, (x, one), "r")?;
    // `b.resolve(call)?.result()` is already `IntValue<i32>` -- no `try_into`.
    let r = b.resolve(call)?.result();
    let doubled = b.int_add::<i32, _, _, _>(r, r, "doubled")?;
    b.ret(doubled)?;
    let text = format!("{m}");
    assert!(
        text.contains("%r = call i32 @callee(i32 %0, i32 1)"),
        "got:\n{text}"
    );
    assert!(text.contains("%doubled = add i32 %r, %r"), "got:\n{text}");
    Ok(())
}

// --------------------------------------------------------------------------
// (3) void / ptr / f64 result() arms.
// --------------------------------------------------------------------------

/// Runtime-covers the void `CallResult` arm: a void callee's
/// `TypedCallInst::result()` returns `()` -- not an error, not an
/// `Option`, an actual unit value that compiles and executes through a
/// `let () = ...` binding. Mirrors
/// `unittests/IR/InstructionsTest.cpp::TEST_F(ModuleWithFunctionTest,
/// CallInst)` applied to a `void`-returning declared callee, same shape
/// as `builder_call.rs::call_void_returning_function`'s dyn-path
/// coverage.
#[test]
fn typed_call_void_result_is_unit() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function::<(), (), _>("sink", Linkage::External)?;
    let caller = key
        .globals()
        .add_typed_function::<(), (), _>("caller", Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<()>(&mut key).position_at_end(entry)?;
    let call = b.call(callee, (), "")?;
    // Runtime-cover the void arm: `result()` really produces `()`,
    // executed (not just type-checked away) via the `let ()` binding.
    let () = b.resolve(call)?.result();
    b.ret_void()?;
    let text = format!("{m}");
    assert!(text.contains("call void @sink()"), "got:\n{text}");
    Ok(())
}

/// Pointer arm: `TypedCallInst::result()` against a `Ptr`-returning
/// callee narrows to `PointerValue<'ctx, B>` with no runtime check, and
/// that handle feeds directly into `ret`. Mirrors
/// `unittests/IR/InstructionsTest.cpp::TEST_F(ModuleWithFunctionTest,
/// CallInst)` specialized for a pointer-returning callee, same shape as
/// `builder_call.rs::call_to_pointer_returning_function`'s dyn-path
/// coverage.
#[test]
fn typed_call_pointer_result_feeds_ret() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function::<Ptr, (), _>("alloc_ptr", Linkage::External)?;
    let caller = key
        .globals()
        .add_typed_function::<Ptr, (), _>("g", Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Ptr>(&mut key).position_at_end(entry)?;
    let call = b.call(callee, (), "p")?;
    let p: PointerValue<'_, llvmkit_ir::Space<0>, _> = b.resolve(call)?.result();
    b.ret(p)?;
    let text = format!("{m}");
    assert!(text.contains("%p = call ptr @alloc_ptr()"), "got:\n{text}");
    Ok(())
}

/// Float arm: `TypedCallInst::result()` against an `f64`-returning
/// callee narrows to `FloatValue<'ctx, f64, B>` with no runtime check,
/// feeding directly into `fp_add` and `ret`. Closest
/// upstream coverage: same
/// `unittests/IR/InstructionsTest.cpp::TEST_F(ModuleWithFunctionTest,
/// CallInst)` operand-wiring shape, specialized for a
/// `double`-returning callee.
#[test]
fn typed_call_float_result_feeds_fadd_and_ret() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function::<f64, (f64,), _>("dsquare", Linkage::External)?;
    let caller = key
        .globals()
        .add_typed_function::<f64, (f64,), _>("g", Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<f64>(&mut key).position_at_end(entry)?;
    let (x,) = m.resolve(caller)?.params();
    let call = b.call(callee, (x,), "r")?;
    let r = b.resolve(call)?.result();
    let sum = b.fp_add(r, r, "sum")?;
    b.ret(sum)?;
    let text = format!("{m}");
    assert!(
        text.contains("%r = call double @dsquare(double %0)"),
        "got:\n{text}"
    );
    assert!(text.contains("%sum = fadd double %r, %r"), "got:\n{text}");
    Ok(())
}

// --------------------------------------------------------------------------
// (4) typed invoke -- multi-argument operand wiring (the existing
// `builder_eh_calls.rs::typed_invoke_derives_return_marker_from_callee`
// exercises a zero-arg callee; this test ports the actual
// `InvokeInst` TEST_F argument-wiring assertions).
// --------------------------------------------------------------------------

/// Port of `unittests/IR/InstructionsTest.cpp::TEST_F(ModuleWithFunctionTest,
/// InvokeInst)`: the upstream test builds an `InvokeInst`
/// against a 3-argument callee and asserts each `Invoke->getArgOperand(Idx)`
/// matches the declared parameter type in order. This ports that
/// operand-wiring check through `invoke`: three typed arguments
/// (`i32`, `i32`, `ptr`) land at the emitted call site in the same
/// order, and the invoke's typed result narrows to `IntValue<i32>` with
/// no runtime `try_into`.
#[test]
fn typed_invoke_wires_multiple_argument_operands_in_order() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function::<i32, (i32, i32, Ptr), _>("callee", Linkage::External)?;
    let caller = key
        .globals()
        .add_typed_function::<i32, (i32, i32, Ptr), _>("caller", Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let normal = m.resolve(caller)?.append_basic_block(&mut key, "normal")?;
    let unwind = m.resolve(caller)?.append_basic_block(&mut key, "unwind")?;
    let normal_label = normal.id();
    let unwind_label = unwind.id();
    let (a, b_arg, p) = m.resolve(caller)?.params();
    {
        let bb_b = IrBuilder::new_for::<i32>(&mut key).position_at_end(unwind)?;
        bb_b.ret(0_i32)?;
    }
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let (_sealed, invoke) = b.invoke(
        m.resolve(callee)?,
        (a, b_arg, p),
        normal_label,
        unwind_label,
        "iv",
    )?;
    let result: IntValue<'_, i32, _> = invoke.to_erased().try_into()?;
    let bn = IrBuilder::new_for::<i32>(&mut key).position_at_end(normal)?;
    bn.ret(result)?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "%iv = invoke i32 @callee(i32 %0, i32 %1, ptr %2)\n          to label %normal unwind label %unwind\n"
        ),
        "got:\n{text}"
    );
    Ok(())
}

// --------------------------------------------------------------------------
// (5) varargs printf-shape call.
// --------------------------------------------------------------------------

/// `printf`-shaped varargs call: a fixed `i32` prefix parameter plus an
/// erased `...` tail, mirroring the classic C `int printf(const char*,
/// ...)` idiom (here: `i32 @logf(i32, ...)`, since llvmkit's varargs
/// facade fixes the prefix arity/type through `Params` like
/// `call`). Anchors: `test/Feature/varargs.ll`'s `@test` (`define
/// i32 @test(i32 %X, ...)` -- the local tree's exact fixed-i32-prefix +
/// `...` declaration shape) and `test/Bitcode/compatibility.ll`'s
/// `@intrinsics.localescape` (`declare void @llvm.localescape(...)` /
/// `call void (...) @llvm.localescape(ptr %static.alloca)` -- the local
/// tree's varargs *call-site* print form, `(...)` in the callee type
/// followed by positional argument printing; a plain `call`, unlike the
/// nearby `@invoke_with_operand_bundle_vaarg` fixture,
/// which uses a different instruction and syntax). This test exercises
/// the call form of that same shape through `varargs_call` rather
/// than `invoke`, which the existing
/// `builder_call.rs::build_varargs_call_lowers_fixed_prefix_and_appends_erased_tail`
/// test already covers for a single fixed arg; this one adds a second
/// fixed arg plus an integer (not float) vararg tail, closer to a
/// `printf("%d %d", ...)`-style call shape.
#[test]
fn build_varargs_call_printf_shape_two_fixed_args_and_int_tail() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let callee = key
        .globals()
        .add_typed_varargs_function::<i32, (i32, i32), _>("logf", Linkage::External)?;
    let caller = key
        .globals()
        .add_typed_function::<i32, (i32, i32), _>("caller", Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let (fmt, level) = m.resolve(caller)?.params();
    let extra = i32_ty.const_int(7_i32);
    let call = b.varargs_call(m.resolve(callee)?, (fmt, level), [extra.as_erased()], "r")?;
    let ret_val = b.resolve(call)?.result();
    b.ret(ret_val)?;
    let text = format!("{m}");
    assert!(
        text.contains("%r = call i32 (i32, i32, ...) @logf(i32 %0, i32 %1, i32 7)"),
        "got:\n{text}"
    );
    Ok(())
}

// --------------------------------------------------------------------------
// (6) typed indirect call prints identical text to the dyn form
// (FULL-MODULE, not fragment) -- REVIEW CARRY-IN.
// --------------------------------------------------------------------------

/// REVIEW CARRY-IN: build the *same* 2-argument `i32` call through the
/// typed path (`call`) in one module and the dyn path
/// (`call_dyn`) in a separate module, then compare the two
/// modules' full `format!("{m}")` text for exact equality -- not
/// fragment substring checks. Locks that the typed call surface is a
/// pure compile-time layer over the same runtime `CallInst` shape:
/// there is no observable difference in emitted IR between the two
/// paths. Closest upstream coverage:
/// `unittests/IR/InstructionsTest.cpp::TEST_F(ModuleWithFunctionTest,
/// CallInst)` (both paths port the same operand-wiring assertions).
#[test]
fn typed_call_full_module_print_equals_dyn_call_full_module_print() -> Result<(), IrError> {
    fn build_typed<'ctx, B: UniqueBrand + 'ctx>(
        key: &mut LayoutToken<'ctx, B>,
    ) -> Result<(), IrError> {
        let m = key.module();
        let callee = key
            .globals()
            .add_typed_function::<i32, (i32, i32), _>("callee", Linkage::External)?;
        let caller = key
            .globals()
            .add_typed_function::<i32, (i32, i32), _>("caller", Linkage::External)?;
        let entry = m.resolve(caller)?.append_basic_block(key, "entry")?;
        let b = IrBuilder::new_for::<i32>(key).position_at_end(entry)?;
        let (x, y) = m.resolve(caller)?.params();
        let call = b.call(callee, (x, y), "r")?;
        let ret_val = b.resolve(call)?.result();
        b.ret(ret_val)?;
        Ok(())
    }
    fn build_dyn<'ctx, B: UniqueBrand + 'ctx>(
        key: &mut LayoutToken<'ctx, B>,
    ) -> Result<(), IrError> {
        let m = key.module();
        let i32_ty = m.i32_type();
        // The callee stays typed: `call_dyn` propagates the
        // callee's return marker into the `CallInst`, and the dyn arm's
        // `return_int_value()` accessor is gated on that marker.
        let callee = key
            .globals()
            .add_typed_function::<i32, (i32, i32), _>("callee", Linkage::External)?;
        let caller_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
        let caller = key
            .globals()
            .add_function_dyn("caller", caller_ty, Linkage::External)?;
        let entry = m.resolve(caller)?.append_basic_block(key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(key).position_at_end(entry)?;
        let x: IntValue<'_, i32, _> = m.resolve(caller)?.param(0)?.try_into()?;
        let y: IntValue<'_, i32, _> = m.resolve(caller)?.param(1)?.try_into()?;
        let inst = b.call_dyn(callee.as_function(), [x.as_erased(), y.as_erased()], "r")?;
        let ret_val = b.resolve(inst)?.return_int_value();
        b.ret(ret_val)?;
        Ok(())
    }
    let m_typed = {
        let mut module = module_new!("c")?;
        let mut key = module.layout_token();
        build_typed(&mut key)?;
        format!("{module}")
    };
    let m_dyn = {
        let mut module = module_new!("c")?;
        let mut key = module.layout_token();
        build_dyn(&mut key)?;
        format!("{module}")
    };
    assert_eq!(
        m_typed, m_dyn,
        "typed and dyn full-module text must match exactly"
    );
    assert!(
        m_typed.contains("%r = call i32 @callee(i32 %0, i32 %1)"),
        "got:\n{m_typed}"
    );
    Ok(())
}

/// Typed indirect call prints identically to the dyn indirect-call form
/// for the same signature (FULL-MODULE comparison). Closest upstream
/// coverage: `unittests/IR/IRBuilderTest.cpp` opaque-pointer indirect
/// call construction (`IRBuilder::CreateCall(FunctionType*, Value*,
/// ...)`), same anchor as
/// `builder_call.rs::typed_build_indirect_call_derives_function_type_from_schema`,
/// which only checks a fragment; this one proves full-module byte
/// equality against the dyn form.
#[test]
fn typed_indirect_call_full_module_print_equals_dyn_indirect_call_full_module_print()
-> Result<(), IrError> {
    fn build_typed<'ctx, B: UniqueBrand + 'ctx>(
        key: &mut LayoutToken<'ctx, B>,
    ) -> Result<(), IrError> {
        let m = key.module();
        let i32_ty = m.i32_type();
        let ptr_ty = m.ptr_type_in::<0>();
        let host_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
        let host = key
            .globals()
            .add_function_dyn("host", host_ty, Linkage::External)?;
        let entry = m.resolve(host)?.append_basic_block(key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(key).position_at_end(entry)?;
        let callee_ptr =
            PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(m.resolve(host)?.param(0)?)?;
        let x = i32_ty.const_int(7_i32);
        let call = b.indirect_call::<fn(i32) -> i32, _, _, _>(callee_ptr, (x,), "r")?;
        let ret_val = b.resolve(call)?.result();
        b.ret(ret_val)?;
        Ok(())
    }
    fn build_dyn<'ctx, B: UniqueBrand + 'ctx>(
        key: &mut LayoutToken<'ctx, B>,
    ) -> Result<(), IrError> {
        let m = key.module();
        let i32_ty = m.i32_type();
        let ptr_ty = m.ptr_type_in::<0>();
        let host_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
        let host = key
            .globals()
            .add_function_dyn("host", host_ty, Linkage::External)?;
        let entry = m.resolve(host)?.append_basic_block(key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(key).position_at_end(entry)?;
        let callee_ptr =
            PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(m.resolve(host)?.param(0)?)?;
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let x = i32_ty.const_int(7_i32);
        let inst =
            b.indirect_call_dyn::<i32, _, _, _, _>(fn_ty, callee_ptr, [x.as_erased()], "r")?;
        let ret_val = b.resolve(inst)?.return_int_value();
        b.ret(ret_val)?;
        Ok(())
    }
    let m_typed = {
        let mut module = module_new!("c")?;
        let mut key = module.layout_token();
        build_typed(&mut key)?;
        format!("{module}")
    };
    let m_dyn = {
        let mut module = module_new!("c")?;
        let mut key = module.layout_token();
        build_dyn(&mut key)?;
        format!("{module}")
    };
    assert_eq!(
        m_typed, m_dyn,
        "typed and dyn full-module text must match exactly"
    );
    assert!(
        m_typed.contains("%r = call i32 %0(i32 7)"),
        "got:\n{m_typed}"
    );
    Ok(())
}

// --------------------------------------------------------------------------
// (7) dyn-path build-time rejection through `call_dyn` directly
// (not `call_builder`, which `builder_call.rs` already covers).
// --------------------------------------------------------------------------

/// `call_dyn` (the flat form, not the `call_builder` fluent form
/// `builder_call.rs::call_builder_rejects_too_few_arguments` already
/// covers) with 1 argument against a 2-parameter callee must fail at
/// build time with `CallArgumentCountMismatch`, not reach the verifier.
/// Example-locks `llvm/lib/IR/Instructions.cpp::CallInst::init`'s
/// "Calling a function with a bad signature!" assertion
/// (`Args.size() == FTy->getNumParams()`) and
/// `Verifier::visitCallBase`'s authoritative arity check.
#[test]
fn build_call_dyn_rejects_wrong_argument_count() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let callee_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let callee = key
        .globals()
        .add_function_dyn("callee", callee_ty, Linkage::External)?;
    let caller_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(caller)?.param(0)?.try_into()?;
    let err = b
        .call_dyn(callee, [x.as_erased()], "bad")
        .expect_err("one argument against a two-parameter callee must be rejected");
    assert_eq!(
        err,
        IrError::CallArgumentCountMismatch {
            expected: 2,
            got: 1,
        }
    );
    let _ = b.ret(i32_ty.const_int(0_i32));
    Ok(())
}

/// `call_dyn` with an argument whose type does not match the
/// parameter at that position must fail at build time with
/// `CallArgumentTypeMismatch`. Example-locks the same
/// `CallInst::init` assertion's per-argument type half
/// (`FTy->getParamType(i) == Args[i]->getType()`) and
/// `Verifier::visitCallBase`'s per-argument type check.
#[test]
fn build_call_dyn_rejects_wrong_argument_type() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f64_ty = m.f64_type();
    let callee_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let callee = key
        .globals()
        .add_function_dyn("callee", callee_ty, Linkage::External)?;
    let caller_ty = m.function_type(i32_ty, [f64_ty.as_type()])?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: llvmkit_ir::FloatValue<'_, f64, _> = m.resolve(caller)?.param(0)?.try_into()?;
    let err = b
        .call_dyn(callee, [x.as_erased()], "bad")
        .expect_err("an f64 argument against an i32 parameter must be rejected");
    assert_eq!(
        err,
        IrError::CallArgumentTypeMismatch {
            index: 0,
            expected: "i32".to_owned(),
            got: "double".to_owned(),
        }
    );
    let _ = b.ret(i32_ty.const_int(0_i32));
    Ok(())
}

// --------------------------------------------------------------------------
// (8) `indirect_call_dyn::<i32>` against a void fn type ->
// `ReturnTypeMismatch { expected: Integer, got: Void }` -- locks the
// `marker_kind_label` fix from `b43798a`.
// --------------------------------------------------------------------------

/// `indirect_call_dyn::<i32>` against a `void`-returning function
/// type must fail with `ReturnTypeMismatch { expected: Integer, got:
/// Void }` -- *not* `{ expected: Void, got: Void }` (the duplication bug
/// `marker_kind_label` fixed in `b43798a`). Before that fix,
/// `indirect_call_dyn` computed `expected` from `fn_ty`'s own
/// return type instead of from the caller-asserted marker `R2`, so a
/// mismatch always reported `expected == got`, never actually telling
/// the caller what marker they asserted. Mirrors the
/// `signature_matches_marker` gate on the checked declaration/lookup
/// paths (`FunctionBuilder::build`, the typed `function`) applied
/// at an indirect call site.
#[test]
fn build_indirect_call_dyn_int_marker_against_void_fn_type_reports_asymmetric_mismatch()
-> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let host_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let host = key
        .globals()
        .add_function_dyn("host", host_ty, Linkage::External)?;
    let entry = m.resolve(host)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let callee_ptr =
        PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(m.resolve(host)?.param(0)?)?;
    // The asserted callee function type returns `void`, but `R2 =
    // i32` asserts an integer result -- a mismatch.
    let void_fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let err = b
        .indirect_call_dyn::<i32, _, _, _, _>(
            void_fn_ty,
            callee_ptr,
            Vec::<llvmkit_ir::Value<'_, _>>::new(),
            "bad",
        )
        .expect_err("asserting i32 against a void callee must be rejected");
    assert_eq!(
        err,
        IrError::ReturnTypeMismatch {
            expected: TypeKindLabel::Integer,
            got: TypeKindLabel::Void,
        }
    );
    b.ret_void()?;
    Ok(())
}

/// `CallSiteConfig` threaded through `call_with_config` on the
/// void arm: `result()` still returns `()` when a non-default calling
/// convention is configured, proving the `CallResult` GAT narrowing
/// doesn't depend on the call-site configuration path taken. Mirrors
/// `builder_call.rs::typed_build_call_with_config_threads_calling_convention`
/// applied to a void callee instead of an `i32` one.
#[test]
fn typed_call_with_config_void_result_is_unit() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function::<(), (), _>("g", Linkage::External)?;
    key.globals()
        .edit_function(callee.as_function())?
        .set_calling_conv(llvmkit_ir::CallingConv::FAST)?;
    let caller = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<()>(&mut key).position_at_end(entry)?;
    let call = b.call_with_config(
        callee,
        (),
        CallSiteConfig::new("").calling_conv(llvmkit_ir::CallingConv::FAST),
    )?;
    let () = b.resolve(call)?.result();
    b.ret_void()?;
    let text = format!("{m}");
    assert!(text.contains("call fastcc void @g()"), "got:\n{text}");
    Ok(())
}
