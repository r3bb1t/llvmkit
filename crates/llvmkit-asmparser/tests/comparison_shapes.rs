//! Parsed comparison observations and their typed mask projections.

use llvmkit_asmparser::parser;
use llvmkit_ir::{
    Bfloat, BinaryOperands, Capability, ComparisonShapeAt, DynBrand, FastMathFlags, FcmpInst,
    FloatValue, FloatingComparisonShape, Half, IcmpKind, InstructionKind, IntValue, IntegerShape,
    IntegerValue, IrError, IrResult, Len, Module, ModuleBrand, PointerShape, ProducesValue,
    ReadOnly, ScalableLen, ScalarOrVector, Space, VectorShape, VectorValue, ViewIn, Width,
};

fn generic_mask_id<'ctx, S, B, C>(
    comparison: FcmpInst<'ctx, S, B, C>,
) -> <S::Mask as IntegerShape>::Id<B>
where
    S: FloatingComparisonShape + ComparisonShapeAt<'ctx, B, C>,
    B: ModuleBrand,
    C: Capability,
{
    let _: <S::OperandId<B> as ViewIn<'ctx, B>>::View<C> =
        BinaryOperands::operands(comparison).lhs();
    ProducesValue::result(comparison).id()
}

/// The comparison operand rules come from `Verifier::visitICmpInst` and
/// `Verifier::visitFCmpInst` in `llvm/lib/IR/Verifier.cpp`. The result rule is
/// `CmpInst::makeCmpResultType` in `llvm/include/llvm/IR/InstrTypes.h`.
/// The typed observations and persistent identities are llvmkit-specific.
#[test]
fn parsed_comparisons_keep_operand_and_mask_shapes() -> IrResult<()> {
    let module = parser::parse_dynamic(
        r#"
define void @compare_shapes(
    <2 x i37> %integers, ptr addrspace(3) %pointer,
    <vscale x 2 x ptr addrspace(3)> %pointers, half %scalar,
    <vscale x 4 x float> %floats_lhs, <vscale x 4 x float> %floats_rhs) {
entry:
    %integers_mask = icmp samesign slt <2 x i37> %integers, %integers
    %pointer_mask = icmp eq ptr addrspace(3) %pointer, null
    %pointers_mask = icmp ne <vscale x 2 x ptr addrspace(3)> %pointers, zeroinitializer
    %scalar_mask = fcmp nnan ogt half %scalar, %scalar
    %floats_mask = fcmp olt <vscale x 4 x float> %floats_lhs, %floats_rhs
    ret void
}
"#,
    )
    .expect("parse comparison shapes")
    .verify()?;
    let block = module
        .functions()
        .next()
        .expect("comparison function")
        .basic_blocks()?
        .next()
        .expect("entry block");
    let classify = |name| {
        block
            .instructions()
            .expect("coherent block")
            .find(|instruction| instruction.name().as_deref() == Some(name))
            .and_then(|instruction| instruction.kind())
    };

    let Some(InstructionKind::Icmp(IcmpKind::VectorInteger(integers))) = classify("integers_mask")
    else {
        panic!("integer vector comparison");
    };
    let integers = integers
        .try_shape::<VectorShape<Width<37>, Len<2>>>()
        .expect("fixed i37 vector operands");
    assert!(integers.has_same_sign());
    assert_eq!(integers.operands().lhs(), integers.operands().rhs());
    let integer_mask: VectorValue<'_, bool, Len<2>, DynBrand, ReadOnly> = integers.result();
    assert_eq!(integer_mask.ty().to_string(), "<2 x i1>");
    assert_eq!(module.resolve(integers.id().result_id())?, integer_mask);

    let Some(InstructionKind::Icmp(IcmpKind::ScalarPointer(pointer))) = classify("pointer_mask")
    else {
        panic!("scalar pointer comparison");
    };
    assert!(pointer.try_shape::<PointerShape<Space<0>>>().is_none());
    let pointer = pointer
        .try_shape::<PointerShape<Space<3>>>()
        .expect("pointer operands in address space 3");
    assert_eq!(pointer.lhs().ty(), pointer.rhs().ty());
    let _: IntValue<'_, bool, DynBrand, ReadOnly> = pointer.result();

    let Some(InstructionKind::Icmp(IcmpKind::VectorPointer(pointers))) = classify("pointers_mask")
    else {
        panic!("pointer vector comparison");
    };
    let pointers = pointers
        .try_shape::<VectorShape<PointerShape<Space<3>>, ScalableLen<2>>>()
        .expect("scalable pointer operands in address space 3");
    let pointer_mask: VectorValue<'_, bool, ScalableLen<2>, DynBrand, ReadOnly> = pointers.result();
    assert_eq!(pointer_mask.ty().to_string(), "<vscale x 2 x i1>");
    assert_eq!(
        pointer_mask.ty().element_count(),
        pointers.operands().rhs().ty().element_count()
    );

    let Some(InstructionKind::Fcmp(ScalarOrVector::Scalar(scalar))) = classify("scalar_mask")
    else {
        panic!("floating-point scalar comparison");
    };
    assert!(scalar.try_shape::<Bfloat>().is_none());
    let scalar = scalar.try_shape::<Half>().expect("half operands");
    let _: FloatValue<'_, Half, DynBrand, ReadOnly> = scalar.lhs();
    let _: IntValue<'_, bool, DynBrand, ReadOnly> = scalar.result();
    assert_eq!(scalar.fast_math_flags(), FastMathFlags::NO_NANS);

    let Some(InstructionKind::Fcmp(ScalarOrVector::Vector(floats))) = classify("floats_mask")
    else {
        panic!("floating-point vector comparison");
    };
    let distinct = floats.operands();
    assert_ne!(distinct.lhs(), distinct.rhs());
    assert_eq!(distinct.lhs().ty(), distinct.rhs().ty());
    assert!(floats.try_shape::<VectorShape<f32, Len<4>>>().is_none());
    let floats = floats
        .try_shape::<VectorShape<f32, ScalableLen<4>>>()
        .expect("scalable float operands");
    let resolved: FcmpInst<'_, VectorShape<f32, ScalableLen<4>>, DynBrand, ReadOnly> =
        module.resolve(floats.id())?;
    assert_eq!(resolved.lhs(), floats.lhs());
    let float_mask: VectorValue<'_, bool, ScalableLen<4>, DynBrand, ReadOnly> = resolved.result();
    assert_eq!(generic_mask_id(resolved), floats.id().result_id());
    assert_eq!(float_mask.ty().to_string(), "<vscale x 4 x i1>");
    assert_eq!(module.resolve(floats.id().result_id())?, float_mask);
    let foreign = Module::dynamic("foreign")?;
    assert!(matches!(
        foreign.resolve(floats.id()),
        Err(IrError::ForeignValueId)
    ));
    Ok(())
}
