use llvmkit_ir::{
    Analyses, ApInt, Dyn, DynBrand, Emission, FunctionPhases, IntDyn, IntValue,
    IntegerPairTypeMismatch, IrBuilder, IrError, IrResult, Linkage, Module, PatchBody,
    iterative_patch, run_function_pass,
};

/// llvmkit-specific persistent receipt and liveness checks. The arithmetic
/// construction follows `llvm/unittests/IR/IRBuilderTest.cpp::WrapFlags`'s
/// two integer argument shape and LLVM's `IRBuilderBase::CreateAdd` and
/// `CreateSub` and `CreateMul` fold-or-insert behavior.
#[test]
fn arithmetic_outcomes_preserve_shape_and_admit_identity() -> IrResult<()> {
    let mut module = Module::dynamic("integer receipts")?;
    let mut layout = module.layout_token();
    let view = layout.module();
    let i32_type = view.i32_type();
    let signature = view.function_type(i32_type, [i32_type.as_type(), i32_type.as_type()])?;
    let function = layout
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let function_view = view.resolve(function)?;
    let entry = function_view.append_basic_block(&mut layout, "entry")?;
    let left: IntValue<'_, i32, _> = function_view.param(0)?.try_into()?;
    let right: IntValue<'_, i32, _> = function_view.param(1)?.try_into()?;
    let builder = IrBuilder::new_for::<Dyn>(&mut layout).try_position_at_end(entry)?;
    let Emission::Reused(folded) = builder.int_add_outcome(1_i32, 2_i32)? else {
        panic!("the normal folder folds 1 + 2");
    };
    assert_eq!(
        builder.resolve(folded)?.as_erased(),
        i32_type.const_int(3).as_erased()
    );
    let Emission::Reused(folded_product) = builder.int_mul_outcome(6_i32, 7_i32)? else {
        panic!("the normal folder folds 6 * 7");
    };
    assert_eq!(
        builder.resolve(folded_product)?.as_erased(),
        i32_type.const_int(42).as_erased()
    );
    let Emission::Inserted(add) = builder.int_add_outcome(left, right)? else {
        panic!("add of two arguments emits a new instruction");
    };
    let Emission::Inserted(sub) = builder.int_sub_outcome(left, right)? else {
        panic!("subtraction of two arguments emits a new instruction");
    };
    let Emission::Inserted(product) = builder.int_mul_outcome(left, right)? else {
        panic!("multiplication of two arguments emits a new instruction");
    };
    let multiply: llvmkit_ir::MulInst<'_, i32, DynBrand> = builder.resolve(product)?;
    assert_eq!(multiply.lhs().id(), left.id());
    assert_eq!(multiply.rhs().id(), right.id());
    assert_eq!(multiply.result().id(), product.result_id());
    let observed = builder.resolve(add)?;
    let lhs: IntValue<'_, i32, _> = observed.lhs();
    assert_eq!(lhs.id(), left.id());
    assert_eq!(observed.rhs().id(), right.id());
    assert_eq!(observed.result().id(), add.result_id());
    let other = Module::dynamic("other owner")?;
    assert!(matches!(other.resolve(add), Err(IrError::ForeignValueId)));
    assert!(matches!(
        other.resolve(product),
        Err(IrError::ForeignValueId)
    ));
    builder.ret(sub.result_id())?;
    let module = module.verify()?;
    assert_eq!(module.resolve(sub)?.result().id(), sub.result_id());

    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let add_view = editor.module().resolve(add)?.as_view();
                let product_view = editor.module().resolve(product)?.as_view();
                for view in [add_view, product_view] {
                    editor.erase(&view.as_non_terminator().expect("arithmetic instruction"))?;
                }
                Ok(())
            })
        },
    );
    let module = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(matches!(module.resolve(add), Err(IrError::ErasedValueId)));
    assert!(matches!(
        module.resolve(product),
        Err(IrError::ErasedValueId)
    ));
    assert_eq!(module.resolve(sub)?.result().id(), sub.result_id());
    Ok(())
}

/// llvmkit-specific pair admission and scoped derivation. The exact operand
/// and result type rule is LLVM's `Verifier::visitBinaryOperator`, and the
/// fold-or-insert behavior follows `IRBuilderBase::CreateAdd`.
#[test]
fn protected_dynamic_integer_pairs_compose_after_one_width_check() -> IrResult<()> {
    let mut module = Module::dynamic("dynamic pairs")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.int_type_n::<37>();
    let signature = ir.function_type(
        integer,
        [
            integer.as_type(),
            integer.as_type(),
            ir.i64_type().as_type(),
        ],
    )?;
    let function = layout
        .globals()
        .add_function_dyn("accumulate", signature, Linkage::External)?;
    let function = ir.resolve(function)?;
    let parameter = |index| {
        Ok::<_, IrError>(IntValue::<IntDyn, _>::try_from(function.param(index)?.as_erased())?.id())
    };
    let (left, right, wide) = (parameter(0)?, parameter(1)?, parameter(2)?);
    let literal = |bits| {
        Ok::<_, IrError>(
            IntValue::<IntDyn, _>::try_from(
                integer
                    .const_ap_int(&ApInt::from_words(37, &[bits]))?
                    .as_erased(),
            )?
            .id(),
        )
    };
    let (one, two, three) = (literal(1)?, literal(2)?, literal(3)?);
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let mut builder = IrBuilder::at_end(&mut layout, entry)?;
    let sum = builder.with_position(|emit| {
        let left = emit.available_value(left)?;
        let right = emit.available_value(right)?;
        let wide = emit.available_value(wide)?;
        assert_eq!(
            emit.admit_integer_pair(left, wide)
                .expect_err("i37 and i64 differ"),
            IntegerPairTypeMismatch
        );
        let pair = emit.admit_integer_pair(left, right)?;
        let combined = emit.int_add_pair(pair)?;
        assert_eq!(combined.lhs().id(), left.id());
        assert_eq!(emit.resolve(combined.rhs().id())?.ty().bit_width(), 37);
        let twice = emit.int_add_pair(combined.swapped())?;
        assert_eq!(twice.lhs().id(), combined.rhs().id());
        assert_eq!(emit.resolve(twice.rhs().id())?.ty().bit_width(), 37);
        let constant_pair =
            emit.admit_integer_pair(emit.available_value(one)?, emit.available_value(two)?)?;
        assert_eq!(emit.int_add_pair(constant_pair)?.rhs().id(), three);
        Ok(twice.rhs().id())
    })?;
    builder.ret(sum)?;
    let ir = module.verify()?.to_string();
    assert_eq!(ir.matches(" = add i37").count(), 2);
    assert!(!ir.contains(" = add i64"));
    Ok(())
}

/// llvmkit-specific receipts through `IRBuilderBase::CreateUDiv`'s exact
/// folder, `CreateShl`'s no-wrap folder and `CreateXor`'s ordinary folder.
#[test]
fn division_shift_and_bitwise_outcomes_keep_folding_and_instruction_identity() -> IrResult<()> {
    let mut module = Module::dynamic("integer receipts")?;
    let mut layout = module.layout_token();
    let view = layout.module();
    let i32_type = view.i32_type();
    let signature = view.function_type(i32_type, [i32_type.as_type()])?;
    let function = layout
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let function = view.resolve(function)?;
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let value: IntValue<'_, i32, _> = function.param(0)?.try_into()?;
    let value_id = value.id();
    let builder = IrBuilder::new_for::<Dyn>(&mut layout).try_position_at_end(entry)?;

    let Emission::Reused(quotient) = builder.int_udiv_outcome(42_i32, 7_i32)? else {
        panic!("constant division folds");
    };
    let six = i32_type.const_int(6_i32);
    assert_eq!(builder.resolve(quotient)?.as_erased(), six.as_erased());
    let Emission::Inserted(shift) = builder.int_shl_outcome(value, quotient)? else {
        panic!("shifting a parameter emits a shift");
    };
    let Emission::Inserted(xor) = builder.int_xor_outcome(shift.result_id(), quotient)? else {
        panic!("xor with the shift result emits an instruction");
    };
    assert_eq!(builder.insert_block().instruction_count()?, 2);

    builder.ret(xor.result_id())?;
    let module = module.verify()?;
    let shift = module.resolve(shift)?;
    let xor = module.resolve(xor)?;
    assert_eq!(shift.lhs().id(), value_id);
    assert_eq!(shift.rhs().id(), quotient);
    assert_eq!(xor.lhs().id(), shift.result().id());
    assert_eq!(xor.rhs().id(), quotient);
    Ok(())
}

/// llvmkit-specific admission for typed vectors in dynamic modules, alongside
/// LLVM `Verifier::visitInstruction`'s module-membership rules. The two
/// foreign operands share an exact type but cannot be used in the receiver.
#[test]
fn typed_vector_arithmetic_refuses_both_operands_from_a_foreign_owner() -> IrResult<()> {
    use llvmkit_ir::{Len, VectorType, VectorValue, lanes};

    let mut foreign = Module::dynamic("foreign")?;
    let mut foreign_layout = foreign.layout_token();
    let origin = foreign_layout.module();
    let vector = VectorType::of(origin.i32_type(), lanes::<4>());
    let signature = origin.function_type(vector, [vector.as_type(), vector.as_type()])?;
    let foreign_function =
        foreign_layout
            .globals()
            .add_function_dyn("operands", signature, Linkage::External)?;
    let foreign_function = origin.resolve(foreign_function)?;
    let left = VectorValue::<i32, Len<4>, _>::try_from(foreign_function.param(0)?.as_erased())?;
    let right = VectorValue::<i32, Len<4>, _>::try_from(foreign_function.param(1)?.as_erased())?;

    let mut module = Module::dynamic("receiver")?;
    let mut layout = module.layout_token();
    let scope = layout.module();
    let signature = scope.function_type_no_parameters(scope.i32_type())?;
    let function = layout
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let entry = scope
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::new_for::<Dyn>(&mut layout).try_position_at_end(entry)?;
    assert!(matches!(
        builder.vector_int_add(left, right, ""),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        builder.vector_int_sub(left, right, ""),
        Err(IrError::ForeignValueId)
    ));
    builder.ret(scope.i32_type().const_int(0))?;
    let module = module.verify()?;
    let block = module
        .resolve(function)?
        .basic_blocks()?
        .next()
        .expect("entry block");
    let mut instructions = block.instructions()?;
    assert!(instructions.next().expect("return").is_terminator());
    assert!(instructions.next().is_none());
    Ok(())
}
