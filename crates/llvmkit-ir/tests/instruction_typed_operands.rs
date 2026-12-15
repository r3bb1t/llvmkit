//! P1 typed-operand coverage.
//!
//! Pointer operands rediscovered through `InstructionKind` come back as
//! [`PointerValue`] rather than the erased `Value`, and a direct call's
//! callee classifies as [`Callee::Direct`] carrying a [`FunctionValue`].

use llvmkit_ir::cmp_predicate::{CmpPredicate, IntPredicate};
use llvmkit_ir::instr_types::BinaryOpcode;
use llvmkit_ir::{
    BinaryOperands, Callee, Classified, Cmp, Dyn, IcmpKind, InstructionKind, InstructionView,
    IntValue, IrBuilder, IrError, Linkage, PointerValue, ProducesValue, TerminatorKind, Value,
    module_new,
};

/// A rediscovered `load`'s pointer operand is statically a `PointerValue`.
#[test]
fn load_pointer_operand_is_typed() -> Result<(), IrError> {
    let mut module = module_new!("typed_load_ptr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let loaded = b.load(i32_ty, p, "v")?;

    let view = InstructionView::try_from(b.resolve(loaded)?)?;
    let Some(InstructionKind::Load(load)) = view.kind() else {
        panic!("expected a load instruction");
    };
    // `pointer()` returns `PointerValue`, not an erased `Value`.
    let ptr: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = load.pointer();
    assert_eq!(ptr.as_erased(), p.as_erased());
    Ok(())
}

/// A direct call classifies its callee as `Direct` carrying the function.
#[test]
fn direct_call_callee_is_direct() -> Result<(), IrError> {
    let mut module = module_new!("direct_call")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let callee_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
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
    let call = b.call_dyn(callee, [x.as_erased()], "r")?;

    match b.resolve(call)?.classify_callee() {
        Callee::Direct(function) => {
            assert_eq!(function.as_erased(), b.resolve(callee)?.as_erased())
        }
        Callee::SignatureMismatch(_) | Callee::Indirect(_) => {
            panic!("expected a direct call to classify as Direct")
        }
    }
    Ok(())
}

/// `classify()` is total: a non-terminator lands in `Inst`, a terminator
/// in `Term`, with no overloaded `None` to forget.
#[test]
fn classify_is_total() -> Result<(), IrError> {
    let mut module = module_new!("classify_total")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let y: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let sum = b.int_add::<i32, _, _, _>(x, y, "s")?;
    b.ret(sum)?;

    let sum_view = InstructionView::try_from(m.resolve(sum)?.as_erased())?;
    assert!(matches!(
        sum_view.classify(),
        Classified::Inst(InstructionKind::Add(_))
    ));

    // The block terminator classifies as Term(Ret) — the case the
    // split kind()/terminator_kind() pair makes easy to miss.
    let term = m
        .resolve(f)?
        .basic_blocks()
        .expect("coherent function body")
        .next()
        .unwrap()
        .terminator()?
        .expect("entry has a terminator");
    assert!(matches!(
        term.classify(),
        Classified::Term(TerminatorKind::Ret(_))
    ));
    Ok(())
}

/// `as_binary_op` groups any arithmetic opcode, and `as_cmp` groups
/// `icmp`/`fcmp` behind a unified predicate.
#[test]
fn binop_and_cmp_groupings() -> Result<(), IrError> {
    let mut module = module_new!("groupings")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    // Non-constant operands so the folder leaves real instructions.
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let y: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let sum = b.int_add::<i32, _, _, _>(x, y, "s")?;
    let cmp = b.icmp_slt::<i32, _, _, _>(x, y, "c")?;

    let sum_view = InstructionView::try_from(b.resolve(sum)?.as_erased())?;
    let bop = sum_view
        .kind()
        .and_then(|k| k.as_binary_op())
        .expect("add classifies as a binary op");
    assert_eq!(bop.opcode(), BinaryOpcode::Add);
    assert!(bop.is_commutative());
    let operands = bop.erased_operands();
    assert_eq!(operands.lhs(), x.as_erased());
    assert_eq!(operands.rhs(), y.as_erased());

    let cmp_view = InstructionView::try_from(b.resolve(cmp)?.as_erased())?;
    let cv = cmp_view
        .kind()
        .and_then(|k| k.as_cmp())
        .expect("icmp classifies as a cmp");
    assert_eq!(cv.predicate(), CmpPredicate::Int(IntPredicate::Slt));
    assert!(cv.is_integer());
    let Cmp::Integer(IcmpKind::ScalarInteger(compare)) = cv else {
        panic!("icmp has scalar integer operands");
    };
    let compare = compare.try_shape::<i32>().expect("icmp has i32 operands");
    let operands = BinaryOperands::operands(compare);
    assert_eq!(operands.lhs(), x);
    assert_eq!(operands.rhs(), y);
    let id = compare.id();
    assert_eq!(b.resolve(id)?.predicate(), IntPredicate::Slt);
    assert_eq!(ProducesValue::result(compare), b.resolve(id.result_id())?);
    assert_eq!(compare.result(), b.resolve(cmp)?);
    Ok(())
}

/// An indirect call (callee is a function-pointer argument) classifies as
/// `Indirect` carrying a `PointerValue`.
#[test]
fn indirect_call_callee_is_indirect() -> Result<(), IrError> {
    let mut module = module_new!("indirect_call")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    // define i32 @caller(ptr %fp) { %r = call i32 %fp(); ret ... }
    let caller_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let fp: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(caller)?.param(0)?.try_into()?;
    let callee_ty = m.function_type(i32_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let call = b.indirect_call_dyn::<i32, _, Value<'_, _>, _, _>(
        callee_ty,
        fp,
        Vec::<Value<'_, _>>::new(),
        "r",
    )?;

    match b.resolve(call)?.classify_callee() {
        Callee::Indirect(pointer) => assert_eq!(pointer.as_erased(), fp.as_erased()),
        Callee::SignatureMismatch(_) | Callee::Direct(_) => {
            panic!("expected an indirect call to classify as Indirect")
        }
    }
    Ok(())
}
