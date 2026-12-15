use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Bfloat, DynBrand, FastMathFlags, FloatDyn, FloatingBinary, FmulId, FnegId, Half,
    InstructionKind, IrResult, Len, LenDyn, ReadOnly, SameOperands, ScalableLen, ScalarOrVector,
    VectorShape, VectorValue,
};

fn operands<I: FloatingBinary>(inst: I, flags: FastMathFlags) -> SameOperands<I::Operand> {
    assert_eq!(inst.fast_math_flags(), flags);
    inst.operands()
}

/// llvm/test/Assembler/fast-math-flags.ll exercises all five vector arithmetic
/// operations. llvm/test/Transforms/InstSimplify/ConstProp/vscale.ll covers
/// scalable arithmetic. Shape and typed ID observations are llvmkit-specific.
#[test]
fn vector_operations_keep_the_exact_count_kind_and_flags() -> IrResult<()> {
    let source = r"
define void @ops(<3 x float> %a, <3 x float> %b, <vscale x 4 x half> %x, <vscale x 4 x half> %y) {
entry:
  %sum = fadd nnan <3 x float> %a, %b
  %difference = fsub ninf <3 x float> %a, %b
  %product = fmul contract <vscale x 4 x half> %x, %y
  %quotient = fdiv arcp <vscale x 4 x half> %x, %y
  %remainder = frem fast <vscale x 4 x half> %x, %y
  ret void
}
";
    let module = parse_dynamic(source).expect("vector arithmetic").verify()?;
    let function = module.resolve(module.function_dyn("ops").expect("ops"))?;
    let entry = function.entry_block()?.expect("entry");
    let mut instructions = entry.instructions()?;
    let mut next = || instructions.next().expect("instruction").kind();
    let Some(InstructionKind::Fadd(ScalarOrVector::Vector(sum))) = next() else {
        panic!("vector fadd");
    };
    let pair: SameOperands<VectorValue<'_, FloatDyn, LenDyn, DynBrand, ReadOnly>> =
        operands(sum, FastMathFlags::NO_NANS);
    assert_eq!(pair.lhs().as_erased(), function.param(0)?.as_erased());
    assert_eq!(pair.rhs().as_erased(), function.param(1)?.as_erased());
    assert_eq!(pair.lhs().ty(), sum.result().ty());
    assert!(
        sum.try_shape::<VectorShape<f32, ScalableLen<3>>>()
            .is_none()
    );
    assert!(sum.try_shape::<VectorShape<f64, Len<3>>>().is_none());
    let sum = sum
        .try_shape::<VectorShape<f32, Len<3>>>()
        .expect("fixed float vector");
    let result: VectorValue<'_, f32, Len<3>, _, ReadOnly> = module.resolve(sum.id().result_id())?;
    assert_eq!(result, sum.result());
    let Some(InstructionKind::Fsub(ScalarOrVector::Vector(difference))) = next() else {
        panic!("vector fsub");
    };
    let difference = module.resolve(difference.id())?;
    assert_eq!(
        operands(difference, FastMathFlags::NO_INFS).lhs(),
        pair.lhs()
    );
    let Some(InstructionKind::Fmul(ScalarOrVector::Vector(product))) = next() else {
        panic!("vector fmul");
    };
    assert!(product.try_shape::<VectorShape<Half, Len<4>>>().is_none());
    assert!(
        product
            .try_shape::<VectorShape<Half, ScalableLen<2>>>()
            .is_none()
    );
    assert!(
        product
            .try_shape::<VectorShape<Bfloat, ScalableLen<4>>>()
            .is_none()
    );
    let product = product
        .try_shape::<VectorShape<Half, ScalableLen<4>>>()
        .expect("scalable half vector");
    let id: FmulId<VectorShape<Half, ScalableLen<4>>, DynBrand> = product.id();
    let pair = operands(module.resolve(id)?, FastMathFlags::ALLOW_CONTRACT);
    assert_eq!(pair.lhs().as_erased(), function.param(2)?.as_erased());
    assert_eq!(pair.rhs().as_erased(), function.param(3)?.as_erased());
    assert_eq!(module.resolve(id.result_id())?, product.result());
    assert_eq!(product.result().ty(), pair.rhs().ty());
    let Some(InstructionKind::Fdiv(ScalarOrVector::Vector(quotient))) = next() else {
        panic!("vector fdiv");
    };
    let left = operands(
        module.resolve(quotient.id())?,
        FastMathFlags::ALLOW_RECIPROCAL,
    )
    .lhs();
    assert_eq!(left.as_erased(), pair.lhs().as_erased());
    let Some(InstructionKind::Frem(ScalarOrVector::Vector(remainder))) = next() else {
        panic!("vector frem");
    };
    let rhs = operands(module.resolve(remainder.id())?, FastMathFlags::fast()).rhs();
    assert_eq!(rhs.as_erased(), pair.rhs().as_erased());
    Ok(())
}

/// llvm/test/Assembler/fast-math-flags.ll and
/// llvm/test/Transforms/InstSimplify/ConstProp/vscale.ll supply the fixed and
/// scalable fneg cases. Shape refinement and typed IDs are llvmkit-specific.
#[test]
fn vector_negation_preserves_exact_element_and_count() -> IrResult<()> {
    let source = r"
define void @neg(<3 x float> %a, <vscale x 4 x half> %b) {
entry:
  %fixed = fneg nnan <3 x float> %a
  %scalable = fneg <vscale x 4 x half> %b
  ret void
}
";
    let module = parse_dynamic(source).expect("vector negation").verify()?;
    let function = module.resolve(module.function_dyn("neg").expect("neg"))?;
    let entry = function.entry_block()?.expect("entry");
    let mut instructions = entry.instructions()?;
    let mut next = || instructions.next().expect("instruction").kind();
    let Some(InstructionKind::Fneg(ScalarOrVector::Vector(fixed))) = next() else {
        panic!("fixed vector fneg");
    };
    let fixed = fixed
        .try_shape::<VectorShape<f32, Len<3>>>()
        .expect("float vector");
    let input: VectorValue<'_, f32, Len<3>, _, ReadOnly> = fixed.operand();
    assert_eq!(input.as_erased(), function.param(0)?.as_erased());
    assert_eq!(input.ty(), fixed.result().ty());
    assert_eq!(fixed.fast_math_flags(), FastMathFlags::NO_NANS);
    let Some(InstructionKind::Fneg(ScalarOrVector::Vector(scalable))) = next() else {
        panic!("scalable vector fneg");
    };
    assert!(scalable.try_shape::<VectorShape<Half, Len<4>>>().is_none());
    assert!(
        scalable
            .try_shape::<VectorShape<Half, ScalableLen<2>>>()
            .is_none()
    );
    assert!(
        scalable
            .try_shape::<VectorShape<Bfloat, ScalableLen<4>>>()
            .is_none()
    );
    let id: FnegId<VectorShape<Half, ScalableLen<4>>, DynBrand> =
        scalable.try_shape().expect("scalable half vector").id();
    let op = module.resolve(id)?;
    assert_eq!(op.fast_math_flags(), FastMathFlags::empty());
    assert_eq!(op.operand().as_erased(), function.param(1)?.as_erased());
    assert_eq!(op.operand().ty(), op.result().ty());
    assert_eq!(module.resolve(id.result_id())?, op.result());
    Ok(())
}
