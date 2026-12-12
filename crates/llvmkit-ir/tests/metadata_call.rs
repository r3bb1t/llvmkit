//! `call` instructions with `metadata` arguments and post-hoc function
//! attributes.
//!
//! Exercises the `MetadataAsValue` bridge (mirrors LLVM's
//! `MetadataAsValue`) that lets a metadata node be passed as a `call`
//! argument — the shape the named-register intrinsics
//! `@llvm.read_register` / `@llvm.write_register` require — plus the
//! `FunctionEditor::add_attribute` setter for forward-declared functions.

use llvmkit_ir::{
    AttrIndex, AttrKind, Attribute, Dyn, IrBuilder, IrError, Linkage, MetadataAttachmentKind,
    NoFolder, Ptr, VerifierRule, module_new,
};

fn assert_line(text: &str, expected: &str) {
    for line in text.lines() {
        if line == expected {
            return;
        }
    }
    panic!("missing line `{expected}` in:\n{text}");
}

fn assert_line_with_fragments(text: &str, fragments: &[&str]) {
    'lines: for line in text.lines() {
        for fragment in fragments {
            if line.find(fragment).is_none() {
                continue 'lines;
            }
        }
        return;
    }
    panic!("missing line with fragments {fragments:?} in:\n{text}");
}

fn assert_no_line_with_fragment(text: &str, fragment: &str) {
    for line in text.lines() {
        assert!(
            line.find(fragment).is_none(),
            "unexpected line containing `{fragment}` in:\n{text}"
        );
    }
}

/// Build the read/write named-register intrinsics, emit calls whose
/// argument is the same `metadata` node, and assert the printed node body is
/// exactly `!{!"rsp"}`. Mirrors `AsmWriter.cpp::writeAsOperandInternal(Value*)`
/// for `MetadataAsValue` call operands.
#[test]
fn call_with_metadata_argument() -> Result<(), IrError> {
    let mut module = module_new!("named_registers")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();

    // !N = !{!"rsp"}  — a tuple whose only operand is the register name.
    let s = key.metadata_string("rsp")?;
    let node = key.metadata_tuple([s])?;
    let md = key.metadata_as_value(node)?;

    // declare i64  @llvm.read_register.i64(metadata)
    let read = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.read_register.i64")?;
    // declare void @llvm.write_register.i64(metadata, i64)
    let write = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.write_register.i64")?;

    // define i64 @get_sp() { %rsp = call ...; call void ...; ret i64 %rsp }
    let host_ty = m.function_type(i64_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let host = key
        .globals()
        .add_function_dyn("get_sp", host_ty, Linkage::External)?;
    let entry = m.resolve(host)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let rsp = b.call_dyn(read, [md], "rsp")?;
    let rsp_val: llvmkit_ir::IntValue<'_, i64, _> = b
        .resolve(rsp)?
        .return_value()
        .expect("read_register returns value")
        .try_into()?;
    b.call_dyn(write, [md, rsp_val.as_erased()], "")?;
    b.ret(rsp_val)?;

    let text = format!("{m}");
    let mut read_line = None;
    let mut write_line = None;
    for line in text.lines() {
        if line
            .find("call i64 @llvm.read_register.i64(metadata ")
            .is_some()
        {
            read_line = Some(line);
        }
        if line
            .find("call void @llvm.write_register.i64(metadata ")
            .is_some()
        {
            write_line = Some(line);
        }
    }
    let read_line = read_line.unwrap_or_else(|| panic!("missing read-register call:\n{text}"));
    let write_line = write_line.unwrap_or_else(|| panic!("missing write-register call:\n{text}"));
    let read_md = read_line
        .split_once("@llvm.read_register.i64(metadata ")
        .and_then(|(_, tail)| tail.strip_suffix(')'))
        .unwrap_or_else(|| panic!("missing read metadata operand:\n{text}"));
    let write_md = write_line
        .split_once("@llvm.write_register.i64(metadata ")
        .and_then(|(_, tail)| tail.split_once(", i64 ").map(|(md, _)| md))
        .unwrap_or_else(|| panic!("missing write metadata operand:\n{text}"));
    assert_eq!(
        read_md, write_md,
        "calls must share one metadata node:\n{text}"
    );
    let expected_node = format!("{read_md} = !{{!\"rsp\"}}");
    assert_line(&text, &expected_node);
    Ok(())
}

/// A forward-declared function gains attributes after creation via
/// `FunctionEditor::add_attribute` / `set_string_attribute`, and they
/// print on the definition. Mirrors `Function::addFnAttr` usage where a
/// declaration is created first and decorated as its body is emitted.
#[test]
fn post_construction_function_attributes() -> Result<(), IrError> {
    let mut module = module_new!("attrs")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;

    // Forward declaration via `add_function_dyn` (no builder).
    let f = key
        .globals()
        .add_function_dyn("trampoline", fn_ty, Linkage::External)?;
    // Body is defined later; decorate the existing value.
    let mut edit = key.globals().edit_function(f)?;
    edit.add_attribute(
        AttrIndex::Function,
        Attribute::enum_attr(AttrKind::NoRedZone).expect("flag attribute"),
    )?;
    edit.add_attribute(
        AttrIndex::Function,
        Attribute::enum_attr(AttrKind::Naked).expect("flag attribute"),
    )?;
    edit.set_string_attribute(AttrIndex::Function, "frame-pointer", "all")?;

    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.ret_void()?;

    let text = format!("{m}");
    assert_line_with_fragments(
        &text,
        &[
            "define void @trampoline()",
            "noredzone",
            "naked",
            r#""frame-pointer"="all""#,
        ],
    );
    Ok(())
}

/// `metadata_as_value` uniques by metadata node (mirrors LLVM's
/// `MetadataAsValue::get`): wrapping the same node twice yields the
/// identical `Value`, so value identity/equality stays meaningful and
/// the use-list is not fragmented across duplicates.
#[test]
fn metadata_as_value_is_uniqued() {
    let mut m = module_new!("u").expect("fresh module");
    let mut key = m.layout_token();
    let s = key.metadata_string("rsp").expect("string");
    let node = key.metadata_tuple([s]).expect("native operand");
    let a = key.metadata_as_value(node).expect("native node");
    let b = key.metadata_as_value(node).expect("native node");
    assert_eq!(a, b, "same metadata node must yield the same Value");
}

/// A bare MDString used through `MetadataAsValue` prints inline as `!"rsp"`,
/// not as a numbered top-level `!N = !"rsp"` definition.
/// Mirrors `AsmWriter.cpp::writeAsOperandInternal(Metadata*)` MDString arm.
#[test]
fn metadata_string_as_value_prints_inline() -> Result<(), IrError> {
    let mut module = module_new!("md_string_value")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let md_ty = m.metadata_type();
    let fn_ty = m.function_type(void_ty.as_type(), [md_ty.as_type()])?;
    let g = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let host_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", host_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let s = key.metadata_string("rsp")?;
    let md = key.metadata_as_value(s)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.call_dyn(g, [md], "")?;
    b.ret_void()?;

    let text = format!("{m}");
    assert_line(&text, r#"  call void @g(metadata !"rsp")"#);
    assert_no_line_with_fragment(&text, r#" = !"rsp""#);
    Ok(())
}

/// Named metadata operands are MDNode references; MDStrings inside those nodes
/// still print inline in the referenced tuple body.
/// Mirrors `AsmWriter.cpp::writeAllMDNodes` emitting only MDNodes while
/// `AsmWriter.cpp::writeAsOperandInternal(Metadata*)` prints MDStrings inline.
#[test]
fn string_referenced_by_named_metadata_is_not_dangling() {
    let mut m = module_new!("d").expect("fresh module");
    let mut key = m.layout_token();
    let s = key.metadata_string("x").expect("string");
    let tuple = key.metadata_tuple([s]).expect("native operand");
    let idx = key.get_or_insert_named_metadata("my.named").unwrap();
    key.named_metadata_add_operand(idx, tuple).unwrap();

    let text = format!("{m}");
    assert_line(&text, r#"!0 = !{!"x"}"#);
    assert_line(&text, "!my.named = !{!0}");
}

/// Mirrors `llvm/test/Analysis/ValueTracking/known-bits-from-range-md.ll`
/// and `llvm/test/Verifier/absolute_symbol.ll` typed integer metadata operands.
#[test]
fn metadata_constant_tuple_prints_typed_constants() {
    let mut m = module_new!("mdc").expect("fresh module");
    let mut key = m.layout_token();
    let i64_ty = key.module().i64_type();
    let one = key
        .metadata_constant(i64_ty.const_int(1_i64))
        .expect("native constant");
    let five = key
        .metadata_constant(i64_ty.const_int(5_i64))
        .expect("native constant");
    let tuple = key.metadata_tuple([one, five]).expect("native operands");
    let idx = key.get_or_insert_named_metadata("ranges").unwrap();
    key.named_metadata_add_operand(idx, tuple).unwrap();

    let text = format!("{m}");
    assert_line(&text, "!0 = !{i64 1, i64 5}");
    assert_line(&text, "!ranges = !{!0}");
}

/// Mirrors `Verifier::visitRangeMetadata` accepting well-formed `!range`
/// metadata on loads.
#[test]
fn range_metadata_on_load_verifies_and_prints() -> Result<(), IrError> {
    let mut module = module_new!("range_ok")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i8_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let ld = b.int_load::<i8, _, _>(p, "v")?;
    let instruction = b.resolve(ld)?.as_erased().id();
    b.ret(ld)?;
    let lo = key.metadata_constant(i8_ty.const_int(0x10_u8))?;
    let hi = key.metadata_constant(i8_ty.const_int(0x20_u8))?;
    let range = key.metadata_tuple([lo, hi])?;
    key.set_instruction_metadata(instruction, MetadataAttachmentKind::Range, range)?;

    m.verify_borrowed()?;
    let text = format!("{m}");
    assert_line(&text, "  %v = load i8, ptr %0, align 1, !range !0");
    assert_line(&text, "!0 = !{i8 16, i8 32}");
    Ok(())
}

/// Mirrors `Verifier::verifyRangeLikeMetadata` rejecting an unfinished
/// range operand list.
#[test]
fn range_metadata_rejects_odd_operand_count() -> Result<(), IrError> {
    let mut module = module_new!("range_odd")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i8_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let ld = b.int_load::<i8, _, _>(p, "v")?;
    let instruction = b.resolve(ld)?.as_erased().id();
    b.ret(ld)?;
    let lo = key.metadata_constant(i8_ty.const_int(0x10_u8))?;
    let range = key.metadata_tuple([lo])?;
    key.set_instruction_metadata(instruction, MetadataAttachmentKind::Range, range)?;

    let err = m
        .verify_borrowed()
        .expect_err("odd range metadata must fail");
    assert!(matches!(
        err,
        IrError::VerifierFailure {
            rule: VerifierRule::RangeMetadataMalformed,
            ..
        }
    ));
    Ok(())
}

/// Mirrors `llvm/test/Verifier/range-2.ll` allowing `!range` on call and
/// invoke return values.
#[test]
fn range_metadata_on_call_and_invoke_verifies() -> Result<(), IrError> {
    let mut module = module_new!("range_call_invoke_ok")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let callee = key
        .globals()
        .add_typed_function::<i8, (Ptr,), _>("callee", Linkage::External)?
        .as_function();
    let lo = key.metadata_constant(i8_ty.const_int(0_i8))?;
    let hi = key.metadata_constant(i8_ty.const_int(1_i8))?;
    let range = key.metadata_tuple([lo, hi])?;

    let call_host_ty = m.function_type(i8_ty, [ptr_ty.as_type()])?;
    let call_host = key
        .globals()
        .add_function_dyn("call_host", call_host_ty, Linkage::External)?;
    let call_entry = m
        .resolve(call_host)?
        .append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(call_entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(call_host)?.param(0)?.try_into()?;
    let call = b.resolve(b.call_dyn(callee, [p.as_erased()], "v")?)?;
    let ret = call.return_int_value();
    b.ret(ret)?;
    key.set_instruction_metadata(
        call.as_view().to_erased().id(),
        MetadataAttachmentKind::Range,
        range,
    )?;

    let invoke_host_ty = m.function_type(i8_ty, [ptr_ty.as_type()])?;
    let invoke_host =
        key.globals()
            .add_function_dyn("invoke_host", invoke_host_ty, Linkage::External)?;
    // `Verifier::visitInvokeInst` requires the unwind destination to be an EH
    // pad, and `visitLandingPadInst` requires the function to carry a
    // `personality`. Neither is what this test is about; without them the
    // module is not IR `llvm-as` accepts.
    key.globals()
        .edit_function(invoke_host)?
        .set_personality_fn(m.ptr_type_in::<0>().const_null())?;
    let entry = m
        .resolve(invoke_host)?
        .append_basic_block(&mut key, "entry")?;
    let normal = m
        .resolve(invoke_host)?
        .append_basic_block(&mut key, "normal")?;
    let unwind = m
        .resolve(invoke_host)?
        .append_basic_block(&mut key, "unwind")?;
    let normal_label = normal.id();
    let unwind_label = unwind.id();
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(invoke_host)?.param(0)?.try_into()?;
    let (_entry, invoke) = IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .invoke_dyn(
            m.resolve(callee)?,
            [p.as_erased()],
            normal_label,
            unwind_label,
            "v",
        )?;
    key.set_instruction_metadata(
        invoke.as_view().to_erased().id(),
        MetadataAttachmentKind::Range,
        range,
    )?;
    let invoke_value: llvmkit_ir::IntValue<'_, i8, _> = invoke.to_erased().try_into()?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(normal)?
        .ret(invoke_value)?;
    let unwind_b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(unwind)?;
    let _closed = unwind_b.landingpad(i8_ty.as_type(), true, "lp")?.finish();
    unwind_b.ret(i8_ty.const_zero())?;

    m.verify_borrowed()
}

/// Mirrors `Verifier::visitInstruction` rejecting `!range` on non
/// load/call/invoke instructions.
#[test]
fn range_metadata_rejects_non_load_call_invoke_user() -> Result<(), IrError> {
    let mut module = module_new!("range_bad_user")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let fn_ty = m.function_type(i8_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let add = b.int_add::<i8, _, _, _>(i8_ty.const_int(1_u8), i8_ty.const_int(2_u8), "sum")?;
    let instruction = b.resolve(add)?.as_erased().id();
    b.ret(add)?;
    let lo = key.metadata_constant(i8_ty.const_int(0x10_u8))?;
    let hi = key.metadata_constant(i8_ty.const_int(0x20_u8))?;
    let range = key.metadata_tuple([lo, hi])?;
    key.set_instruction_metadata(instruction, MetadataAttachmentKind::Range, range)?;

    let err = m
        .verify_borrowed()
        .expect_err("range metadata on add must fail");
    assert!(matches!(
        err,
        IrError::VerifierFailure {
            rule: VerifierRule::RangeMetadataInvalidAttachment,
            ..
        }
    ));
    Ok(())
}

/// Mirrors `llvm/test/Verifier/absolute_symbol.ll` rejecting
/// `!absolute_symbol !{i64 0, i64 0}` as an empty range.
#[test]
fn absolute_symbol_zero_zero_is_empty_range() -> Result<(), IrError> {
    let mut module = module_new!("absolute_symbol_bad")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let g = key
        .globals()
        .add_global("absolute_zero_zero", i8_ty.const_zero())?;
    let lo = key.metadata_constant(i64_ty.const_int(0_i64))?;
    let hi = key.metadata_constant(i64_ty.const_int(0_i64))?;
    let range = key.metadata_tuple([lo, hi])?;
    key.globals()
        .edit_global(g)?
        .set_metadata(MetadataAttachmentKind::AbsoluteSymbol, range)?;

    let err = m
        .verify_borrowed()
        .expect_err("zero-zero absolute_symbol range must fail");
    assert!(matches!(
        err,
        IrError::VerifierFailure {
            rule: VerifierRule::RangeMetadataMalformed,
            ..
        }
    ));
    Ok(())
}
