use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    AddInst, DynBrand, InstructionKind, IntDyn, IntValue, IntegerBinary, IntegerShape,
    IntegerValue, IrResult, Len, Module, ModuleBrand, ModuleState, ReadOnly, SameOperands,
    ScalableLen, ScalarOrVector, VectorShape,
};

fn integer_operands<I: IntegerBinary>(instruction: I) -> SameOperands<I::Operand> {
    instruction.operands()
}

fn resolve_left<'ctx, B: ModuleBrand, M: ModuleState, I: IntegerBinary>(
    module: &'ctx Module<B, M>,
    instruction: I,
) -> IrResult<I::Operand>
where
    I::Operand: IntegerValue<'ctx, B, Capability = M::Capability>,
{
    let id: <<I::Operand as IntegerValue<'ctx, B>>::Shape as IntegerShape>::Id<B> =
        instruction.operands().lhs().id();
    module.resolve(id)
}

fn add_left(add: AddInst<'_, i64, DynBrand, ReadOnly>) -> IntValue<'_, i64, DynBrand, ReadOnly> {
    add.lhs()
}

/// The verified scalar add and sub from `llvm/test/Assembler/flags.ll`.
/// Shape refinement, typed IDs and operand relationships are llvmkit-specific
/// observations of those instructions. The original flag checks still run in
/// `parser_modifiers.rs`.
#[test]
fn scalar_arithmetic_preserves_dynamic_and_refined_shapes() -> IrResult<()> {
    const ADD: &str = include_str!("fixtures/upstream/Assembler/flags/nuw_nsw_add_round_trips.ll");
    const SUB: &str = include_str!("fixtures/upstream/Assembler/flags/nuw_nsw_sub_round_trips.ll");
    let module = parse_dynamic(format!("{ADD}\n{SUB}"))
        .expect("LLVM flags fixtures parse")
        .verify()?;
    for (name, kind) in [("add_both", true), ("sub_both", false)] {
        let function = module.resolve(module.function_dyn(name).expect("fixture function"))?;
        let block = function.basic_blocks()?.next().expect("entry block");
        let view = block.instructions()?.next().expect("binary instruction");
        let left = function.param(0)?.as_erased().id();
        let right = function.param(1)?.as_erased().id();
        let pair: SameOperands<IntValue<'_, IntDyn, _, ReadOnly>> = match view.kind() {
            Some(InstructionKind::Add(ScalarOrVector::Scalar(add))) if kind => {
                let typed = add.try_shape::<i64>().expect("verified i64 operation");
                assert!(add.try_shape::<i32>().is_none());
                assert_eq!(add_left(typed).as_erased().id(), left);
                assert_eq!(
                    module.resolve(typed.id())?.result().id(),
                    typed.id().result_id()
                );
                assert!(typed.has_no_unsigned_wrap());
                assert!(typed.has_no_signed_wrap());
                integer_operands(add)
            }
            Some(InstructionKind::Sub(ScalarOrVector::Scalar(sub))) if !kind => {
                let typed = sub.try_shape::<i64>().expect("verified i64 operation");
                let resolved = module.resolve(typed.id())?;
                assert_eq!(integer_operands(resolved).rhs().as_erased().id(), right);
                assert_eq!(resolve_left(&module, resolved)?.as_erased().id(), left);
                assert_eq!(resolved.result().id(), typed.id().result_id());
                integer_operands(sub)
            }
            actual => panic!("expected a scalar {name}, got {actual:?}"),
        };
        assert_eq!(pair.lhs().ty(), pair.rhs().ty());
        assert_eq!(pair.lhs().ty().bit_width(), 64);
        assert_eq!(pair.swapped().rhs().as_erased().id(), left);
        assert_eq!(pair.swapped().lhs().as_erased().id(), right);
    }
    Ok(())
}

/// Uses `llvm/test/Assembler/constant-splat.ll`'s vector add. The corpus
/// retains the upstream output comparison. The classified shape and typed
/// ID checks here are specific to llvmkit.
#[test]
fn vector_arithmetic_preserves_width_and_count_in_the_id() -> IrResult<()> {
    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Assembler/constant-splat.ll"
    ))
    .expect("LLVM splat fixture parses")
    .verify()?;
    let vector_add = module
        .functions()
        .flat_map(|function| function.basic_blocks().expect("verified body"))
        .flat_map(|block| block.instructions().expect("verified block"))
        .find_map(|instruction| match instruction.kind() {
            Some(InstructionKind::Add(ScalarOrVector::Vector(add))) => Some(add),
            _ => None,
        })
        .expect("fixture's vector add");
    assert!(vector_add.try_shape::<i32>().is_none());
    assert!(
        vector_add
            .try_shape::<VectorShape<i32, ScalableLen<4>>>()
            .is_none()
    );
    assert!(vector_add.try_shape::<VectorShape<i64, Len<4>>>().is_none());
    let add = vector_add
        .try_shape::<VectorShape<i32, Len<4>>>()
        .expect("four i32 lanes");
    let resolved = module.resolve(add.id())?;
    let pair = integer_operands(resolved);
    assert_eq!(pair.lhs().ty(), pair.rhs().ty());
    assert_eq!(pair.lhs().ty().min_len().get(), 4);
    assert_eq!(module.resolve(add.id().result_id())?, resolved.result());
    assert_eq!(resolve_left(&module, resolved)?, pair.lhs());
    Ok(())
}

/// llvmkit-specific refinement of arbitrary element width and scalability.
/// `llvm/test/Transforms/InstSimplify/ConstProp/vscale.ll` exercises the
/// same scalable add opcode. The i37 operands here distinguish a custom
/// width from the native Rust scalar widths.
#[test]
fn scalable_arithmetic_keeps_its_exact_element_type_and_minimum() -> IrResult<()> {
    use llvmkit_ir::Width;

    let module = parse_dynamic(
        r"
define <vscale x 4 x i37> @wide(<vscale x 4 x i37> %left, <vscale x 4 x i37> %right) {
  %sum = add <vscale x 4 x i37> %left, %right
  ret <vscale x 4 x i37> %sum
}
",
    )
    .expect("scalable integer IR parses")
    .verify()?;
    let function = module.resolve(module.function_dyn("wide").expect("fixture function"))?;
    let instruction = function
        .basic_blocks()?
        .next()
        .expect("entry block")
        .instructions()?
        .next()
        .expect("vector add");
    let Some(InstructionKind::Add(ScalarOrVector::Vector(add))) = instruction.kind() else {
        panic!("expected a vector add");
    };
    assert!(add.try_shape::<VectorShape<Width<37>, Len<4>>>().is_none());
    assert!(
        add.try_shape::<VectorShape<Width<38>, ScalableLen<4>>>()
            .is_none()
    );
    let add = add
        .try_shape::<VectorShape<Width<37>, ScalableLen<4>>>()
        .expect("scalable i37 add");
    let output = module.resolve(add.id().result_id())?;
    let count = output.ty().element_count();
    assert!(count.is_scalable());
    assert_eq!(count.known_min().get(), 4);
    assert_eq!(output.ty().element().to_string(), "i37");
    assert_eq!(module.resolve(add.id())?.operands().rhs().ty(), output.ty());
    Ok(())
}

/// llvmkit-specific integer multiply observation. LLVM's fixed vector
/// multiply from `test/Transforms/InstSimplify/rem.ll` and scalable
/// multiply from `test/Transforms/InstSimplify/ConstProp/vscale.ll` anchor the
/// two shape cases. An arbitrary i37 element width exercises exact type
/// preservation under `Verifier::visitBinaryOperator`.
#[test]
fn vector_multiply_retains_its_flags_shape_and_identity() -> IrResult<()> {
    use llvmkit_ir::{
        IntegerShapeAt, IsValue, MulInst, OverflowingBinaryOperator, Verified, Width,
    };

    fn check_product<'ctx, S: IntegerShapeAt<'ctx, DynBrand, ReadOnly>>(
        module: &'ctx Module<DynBrand, Verified>,
        product: MulInst<'ctx, S, DynBrand, ReadOnly>,
    ) -> IrResult<()> {
        let id = product.id();
        let resolved = module.resolve(id)?;
        let result: S::Value = module.resolve(id.result_id())?;
        let lhs: S::Value = resolve_left(module, resolved)?;
        assert_eq!(lhs.as_erased(), resolved.lhs().as_erased());
        assert_eq!(result.as_erased(), resolved.result().as_erased());
        assert!(OverflowingBinaryOperator::has_no_unsigned_wrap(resolved));
        assert!(OverflowingBinaryOperator::has_no_signed_wrap(resolved));
        Ok(())
    }

    for (spelling, scalable) in [("<2 x i37>", false), ("<vscale x 2 x i37>", true)] {
        let module = parse_dynamic(format!(
            "define {spelling} @product({spelling} %left, {spelling} %right) {{
               %product = mul nuw nsw {spelling} %left, %right
               ret {spelling} %product
}}
"
        ))
        .expect("integer vector multiply parses")
        .verify()?;
        let function = module.resolve(module.function_dyn("product").expect("fixture function"))?;
        let block = function.entry_block()?.expect("entry block");
        let instruction = block.instructions()?.next().expect("multiply instruction");
        let Some(InstructionKind::Mul(ScalarOrVector::Vector(multiply))) = instruction.kind()
        else {
            panic!("expected a vector multiply");
        };
        let operands = integer_operands(multiply);
        assert_eq!(operands.lhs().ty(), operands.rhs().ty());
        assert_eq!(operands.lhs().ty(), multiply.result().ty());
        assert_eq!(operands.lhs().ty().integer_element().bit_width(), 37);
        assert_eq!(operands.lhs().ty().is_scalable(), scalable);
        assert!(multiply.try_shape::<VectorShape<i32, Len<2>>>().is_none());
        if scalable {
            assert!(
                multiply
                    .try_shape::<VectorShape<Width<37>, Len<2>>>()
                    .is_none()
            );
            let multiply = multiply
                .try_shape::<VectorShape<Width<37>, ScalableLen<2>>>()
                .expect("exact scalable shape");
            check_product(&module, multiply)?;
        } else {
            assert!(
                multiply
                    .try_shape::<VectorShape<Width<37>, ScalableLen<2>>>()
                    .is_none()
            );
            let multiply = multiply
                .try_shape::<VectorShape<Width<37>, Len<2>>>()
                .expect("exact fixed shape");
            check_product(&module, multiply)?;
        }
    }
    Ok(())
}
