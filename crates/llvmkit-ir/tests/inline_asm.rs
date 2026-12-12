//! Inline assembly as a `call` callee. Exercises the `InlineAsm` value
//! (mirrors LLVM's `InlineAsm`) and the `asm "...", "..."` printer path in
//! the asm-writer's `CallInst` arm.

use llvmkit_ir::{AsmDialect, Dyn, IrBuilder, IrError, Linkage, module_new};

/// `%r = call i64 asm sideeffect "add $1, $0", "=r,r,r"(i64 %a, i64 %b)`.
/// Mirrors `AsmWriter.cpp::writeAsOperandInternal(Value*)` inline-asm arm.
/// Asserts the `asm` keyword, the `sideeffect` flag, the constraint
/// string, the call result type (`i64`, not the callee's `ptr` type), and
/// the argument operands all print.
#[test]
fn inline_asm_call_with_side_effects() -> Result<(), IrError> {
    let mut module = module_new!("inline_asm")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();

    // The function the host body lives in: i64 @add_via_asm(i64 %a, i64 %b).
    let host_ty = m.function_type(i64_ty, [i64_ty.as_type(), i64_ty.as_type()])?;
    let host = key
        .globals()
        .add_function_dyn("add_via_asm", host_ty, Linkage::External)?;
    let entry = m.resolve(host)?.append_basic_block(&mut key, "entry")?;

    let a = m.resolve(host)?.param(0).expect("param 0");
    let bb = m.resolve(host)?.param(1).expect("param 1");

    // i64 (i64, i64) inline asm with sideeffect.
    let asm_fn_ty = m.function_type(i64_ty, [i64_ty.as_type(), i64_ty.as_type()])?;
    let asm = key.inline_asm(
        asm_fn_ty,
        "add $1, $0",
        "=r,r,r",
        llvmkit_ir::InlineAsmOptions::new().side_effects(),
    )?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let r = b.inline_asm_call::<i64, _, _, _>(asm, [a, bb], "r")?;
    let ret = b.resolve(r)?.return_int_value();
    b.ret(ret)?;

    let text = format!("{m}");

    // The callee prints as the `asm` form, with the `sideeffect` keyword.
    assert!(
        text.contains(r#"call i64 asm sideeffect "add"#),
        "expected `call i64 asm sideeffect \"add`:\n{text}"
    );
    // The constraint string, immediately followed by the `(i64 ...)` args.
    assert!(
        text.contains(r#", "=r,r,r"(i64 "#),
        "expected constraint + arg list:\n{text}"
    );
    // The asm value's pointer type must NOT leak into the printed call.
    assert!(
        !text.contains("call ptr asm"),
        "call result type must be the asm return type, not ptr:\n{text}"
    );
    // No `@name` callee operand for the asm form.
    assert!(
        !text.contains("call i64 @"),
        "inline-asm callee must not print as @name:\n{text}"
    );
    Ok(())
}

/// A no-`sideeffect` inline-asm call: the `sideeffect` keyword must be
/// absent, but the bare `asm` keyword is still present.
/// Mirrors `AsmWriter.cpp::writeAsOperandInternal(Value*)` inline-asm arm.
#[test]
fn inline_asm_call_without_side_effects() -> Result<(), IrError> {
    let mut module = module_new!("inline_asm_pure")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();

    let host_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let host = key
        .globals()
        .add_function_dyn("neg_via_asm", host_ty, Linkage::External)?;
    let entry = m.resolve(host)?.append_basic_block(&mut key, "entry")?;

    let x = m.resolve(host)?.param(0).expect("param 0");

    let asm_fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let asm = key.inline_asm(
        asm_fn_ty,
        "neg $0",
        "=r,0",
        llvmkit_ir::InlineAsmOptions::new(),
    )?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let r = b.inline_asm_call::<i32, _, _, _>(asm, [x], "r")?;
    let ret = b.resolve(r)?.return_int_value();
    b.ret(ret)?;

    let text = format!("{m}");

    assert!(
        text.contains(r#"call i32 asm "neg"#),
        "expected `call i32 asm \"neg`:\n{text}"
    );
    assert!(
        !text.contains("sideeffect"),
        "no-sideeffect asm must not print the sideeffect keyword:\n{text}"
    );
    Ok(())
}

/// A multi-line AT&T asm template: the embedded newline must be escaped in
/// the printed string (mirrors `module asm` / string-constant escaping),
/// not emitted as a literal line break inside the quotes.
/// Mirrors `AsmWriter.cpp::writeAsOperandInternal(Value*)` string escaping for
/// inline-asm callee operands.
#[test]
fn inline_asm_multiline_escapes_newline() -> Result<(), IrError> {
    let mut module = module_new!("inline_asm_multiline")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();

    let host_ty = m.function_type_no_parameters(void_ty.as_type())?;
    let host = key
        .globals()
        .add_function_dyn("fence_via_asm", host_ty, Linkage::External)?;
    let entry = m.resolve(host)?.append_basic_block(&mut key, "entry")?;

    let asm_fn_ty = m.function_type_no_parameters(void_ty.as_type())?;
    // Two instructions separated by a newline in the template.
    let asm = key.inline_asm(
        asm_fn_ty,
        "nop\nnop",
        "",
        llvmkit_ir::InlineAsmOptions::new().side_effects(),
    )?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    b.inline_asm_call::<(), _, _, _>(asm, Vec::<llvmkit_ir::Value<'_, _>>::new(), "")?;
    b.ret_void()?;

    let text = format!("{m}");

    // The newline is escaped as `\0A`. `llvm::printEscapedString` writes
    // `hexdigit(C >> 4)` / `hexdigit(C & 0x0F)`, whose `LowerCase` parameter
    // defaults to `false`, so the digits are uppercase — matched exactly here
    // rather than case-insensitively, which is what let the lowercase
    // spelling live.
    assert!(
        text.contains(r#""nop\0Anop""#),
        "embedded newline must be escaped as \\0A, not a literal break:\n{text}"
    );
    // And there must be no raw newline inside the quoted asm template.
    assert!(
        !text.contains("\"nop\nnop\""),
        "asm template must not contain a literal newline:\n{text}"
    );
    Ok(())
}

/// Indirect call return marker must match the explicit function type.
/// Mirrors `IRBuilder::CreateCall(FunctionType*, Value*, ...)`, where the
/// result type is determined by `FunctionType`.
#[test]
fn indirect_call_rejects_wrong_return_marker() -> Result<(), IrError> {
    let mut module = module_new!("indirect_marker")?;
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
    let callee_ptr = llvmkit_ir::PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(
        m.resolve(host)?.param(0).expect("callee ptr"),
    )?;
    let callee_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let err = b
        .indirect_call_dyn::<i64, _, _, _, _>(
            callee_ty,
            callee_ptr,
            Vec::<llvmkit_ir::Value<'_, _>>::new(),
            "bad",
        )
        .expect_err("void function type cannot produce i64 call marker");
    assert!(
        err.to_string().contains("return"),
        "unexpected error: {err}"
    );
    Ok(())
}

/// Label constraints are only legal with `callbr`, not ordinary `call`.
/// Mirrors `Verifier::verifyInlineAsmCall` label constraint check.
#[test]
fn inline_asm_call_rejects_label_constraint() -> Result<(), IrError> {
    let mut module = module_new!("asm_label_constraint")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let host_ty = m.function_type_no_parameters(void_ty.as_type())?;
    let host = key
        .globals()
        .add_function_dyn("host", host_ty, Linkage::External)?;
    let entry = m.resolve(host)?.append_basic_block(&mut key, "entry")?;
    let asm_ty = m.function_type_no_parameters(void_ty.as_type())?;
    let asm = key.inline_asm(asm_ty, "", "!i", llvmkit_ir::InlineAsmOptions::new())?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.inline_asm_call::<(), _, _, _>(asm, Vec::<llvmkit_ir::Value<'_, _>>::new(), "")?;
    b.ret_void()?;
    let err = m
        .verify_borrowed()
        .expect_err("ordinary call with label constraint must fail");
    assert!(
        err.to_string()
            .contains("Label constraints can only be used with callbr"),
        "unexpected error: {err}"
    );
    Ok(())
}

/// Intel-dialect asm prints the `inteldialect` keyword after `asm`.
/// Mirrors `AsmWriter.cpp::writeAsOperandInternal(Value*)` inline-asm dialect
/// keyword printing.
#[test]
fn inline_asm_intel_dialect_keyword() -> Result<(), IrError> {
    let mut module = module_new!("inline_asm_intel")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();

    let host_ty = m.function_type(i64_ty, [i64_ty.as_type()])?;
    let host = key
        .globals()
        .add_function_dyn("id_via_asm", host_ty, Linkage::External)?;
    let entry = m.resolve(host)?.append_basic_block(&mut key, "entry")?;
    let x = m.resolve(host)?.param(0).expect("param 0");

    let asm_fn_ty = m.function_type(i64_ty, [i64_ty.as_type()])?;
    let asm = key.inline_asm(
        asm_fn_ty,
        "mov $0, $1",
        "=r,r",
        llvmkit_ir::InlineAsmOptions::new().with_dialect(AsmDialect::Intel),
    )?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let r = b.inline_asm_call::<i64, _, _, _>(asm, [x], "r")?;
    let ret = b.resolve(r)?.return_int_value();
    b.ret(ret)?;

    let text = format!("{m}");
    assert!(
        text.contains(r#"asm inteldialect "mov"#),
        "Intel dialect must print the inteldialect keyword:\n{text}"
    );
    Ok(())
}
