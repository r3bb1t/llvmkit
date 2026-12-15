use llvmkit_ir::{
    Analyses, BuilderError, Dyn, DynBrand, Emission, FaddId, FaddInst, FastMathFlags, FloatDyn,
    FloatValue, FloatingBinary, FloatingShapeAt, FloatingValue, FnegId, FnegInst, FunctionPhases,
    InstructionKind, IrBuilder, IrError, IrResult, Linkage, Module, ModuleBrand, ModuleState,
    OperandCheck, PatchBody, ProducesValue, ReadOnly, SameOperands, ScalarOrVector,
    iterative_patch, run_function_pass,
};

// This body must compile for an arbitrary shape, owner and observation.
// No boolean comparison mask or second shape lookup is involved.
fn resolved_sum<
    'ctx,
    B: ModuleBrand,
    M: ModuleState,
    S: FloatingShapeAt<'ctx, B, M::Capability>,
>(
    module: &'ctx Module<B, M>,
    id: FaddId<S, B>,
) -> IrResult<S::Value> {
    let inst: FaddInst<'ctx, S, B, M::Capability> = module.resolve(id)?;
    let _: S::Value = module.resolve(inst.lhs().id())?;
    let _: SameOperands<S::Value> = inst.operands();
    let result: S::Value = module.resolve(id.result_id())?;
    Ok(result)
}

fn check_flags<I: FloatingBinary>(inst: I) -> I::Operand {
    assert_eq!(inst.fast_math_flags(), FastMathFlags::fast());
    inst.result()
}

/// llvm/unittests/IR/IRBuilderTest.cpp IRBuilderTest.FastMathFlags and
/// llvm/include/llvm/IR/IRBuilder.h IRBuilderBase::CreateFAddFMF.
/// Typed fold and insertion identities and liveness are llvmkit-specific.
#[test]
fn arithmetic_outcomes_retain_float_kind_flags_and_liveness() -> IrResult<()> {
    let mut module = Module::dynamic("fp outcomes")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.f32_type();
    let function = key.globals().add_function_dyn(
        "f",
        ir.function_type(ty, [ty.as_type(), ty.as_type()])?,
        Linkage::External,
    )?;
    let f = ir.resolve(function)?;
    let entry = f.append_basic_block(&mut key, "entry")?;
    let left: FloatValue<'_, f32, _> = f.param(0)?.try_into()?;
    let right: FloatValue<'_, f32, _> = f.param(1)?.try_into()?;
    let builder = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(entry)?
        .with_fast_math_flags(FastMathFlags::fast());
    let Emission::Reused(folded) = builder.fp_add_outcome(1_f32, 2_f32)? else {
        panic!("constant arithmetic folds");
    };
    assert_eq!(
        builder.resolve(folded)?.as_erased(),
        ty.const_float(3.0).as_erased()
    );
    assert_eq!(builder.insert_block().instruction_count()?, 0);
    let Emission::Inserted(sum) = builder.fp_add_outcome(left, right)? else {
        panic!("the normal folder keeps an addition of arguments");
    };
    let Emission::Inserted(difference) = builder.fp_sub_outcome(left, right)? else {
        panic!("argument subtraction");
    };
    let Emission::Inserted(product) = builder.fp_mul_outcome(difference.result_id(), right)? else {
        panic!("argument multiplication");
    };
    let Emission::Inserted(quotient) = builder.fp_div_outcome(product.result_id(), right)? else {
        panic!("argument division");
    };
    let Emission::Inserted(remainder) = builder.fp_rem_outcome(quotient.result_id(), right)? else {
        panic!("argument remainder");
    };
    let _: FloatValue<'_, f32, _> = resolved_sum(ir, sum)?;
    assert_eq!(check_flags(builder.resolve(sum)?).id(), sum.result_id());
    assert_eq!(
        check_flags(builder.resolve(difference)?).id(),
        difference.result_id()
    );
    assert_eq!(
        check_flags(builder.resolve(product)?).id(),
        product.result_id()
    );
    assert_eq!(
        check_flags(builder.resolve(quotient)?).id(),
        quotient.result_id()
    );
    assert_eq!(
        check_flags(builder.resolve(remainder)?).id(),
        remainder.result_id()
    );
    builder.ret(remainder.result_id())?;
    let module = module.verify()?;
    let result: FloatValue<'_, f32, DynBrand, ReadOnly> = resolved_sum(&module, sum)?;
    assert_eq!(result.id(), sum.result_id());
    let other = Module::dynamic("other")?;
    assert!(matches!(other.resolve(sum), Err(IrError::ForeignValueId)));
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let unused = editor.module().resolve(sum)?.as_view();
                editor.erase(&unused.as_non_terminator().expect("floating arithmetic"))?;
                Ok(())
            })
        },
    );
    let module = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(matches!(module.resolve(sum), Err(IrError::ErasedValueId)));
    assert!(matches!(
        module.resolve(sum.result_id()),
        Err(IrError::ErasedValueId)
    ));
    assert_eq!(
        module.resolve(remainder)?.result().id(),
        remainder.result_id()
    );
    Ok(())
}

/// llvm/lib/IR/Verifier.cpp Verifier::visitBinaryOperator requires exact
/// operand types. Equal bit widths for half and bfloat are insufficient.
#[test]
fn dynamic_kinds_must_match_before_a_typed_outcome() -> IrResult<()> {
    let mut module = Module::dynamic("fp kinds")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.half_type();
    let f = key.globals().add_function_dyn(
        "halves",
        ir.function_type(ty, [ty.as_type(), ir.bfloat_type().as_type()])?,
        Linkage::External,
    )?;
    let function = ir.resolve(f)?;
    let entry = function.append_basic_block(&mut key, "entry")?;
    let half: FloatValue<'_, FloatDyn, _> = function.param(0)?.try_into()?;
    let bfloat: FloatValue<'_, FloatDyn, _> = function.param(1)?.try_into()?;
    let builder = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
    assert!(matches!(
        builder.fp_mul_outcome(half, bfloat),
        Err(IrError::Builder(BuilderError::OperandTypesDiffer {
            operation: OperandCheck::FloatingPointBinaryOperator,
        }))
    ));
    assert_eq!(builder.insert_block().instruction_count()?, 0);
    let Emission::Inserted(id) = builder.fp_add_outcome(half, half)? else {
        panic!("add of two arguments");
    };
    let typed = builder.resolve(id)?;
    let kind = typed.as_view().kind().expect("floating arithmetic");
    let pair = kind
        .as_binary_op()
        .expect("binary arithmetic")
        .erased_operands();
    assert_eq!(pair.lhs(), half.as_erased());
    assert_eq!(pair.rhs(), half.as_erased());
    let llvmkit_ir::InstructionKind::Fadd(llvmkit_ir::ScalarOrVector::Scalar(sum)) = kind else {
        panic!("floating scalar addition");
    };
    assert_eq!(sum.id(), id);
    assert_eq!(sum.fast_math_flags(), FastMathFlags::empty());
    assert!(typed.try_shape::<llvmkit_ir::Bfloat>().is_none());
    assert!(typed.try_shape::<llvmkit_ir::Half>().is_some());
    builder.ret(id.result_id())?;
    module.verify()?;
    Ok(())
}

/// llvm/unittests/IR/IRBuilderTest.cpp IRBuilderTest.UnaryOperators checks
/// fast-math flags and excludes binary operations. IRBuilderBase::CreateFNegFMF
/// also delegates constants to the normal folder before inserting.
#[test]
fn negation_preserves_the_operand_kind_and_distinguishes_folds() -> IrResult<()> {
    fn observe<'ctx, B: ModuleBrand, M: ModuleState, S: FloatingShapeAt<'ctx, B, M::Capability>>(
        module: &'ctx Module<B, M>,
        id: FnegId<S, B>,
    ) -> IrResult<(S::Value, S::Value)> {
        let inst: FnegInst<'ctx, S, B, M::Capability> = module.resolve(id)?;
        Ok((inst.operand(), ProducesValue::result(inst)))
    }

    let mut module = Module::dynamic("negate")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.f32_type();
    let f = key.globals().add_function_dyn(
        "neg",
        ir.function_type(ty, [ty.as_type()])?,
        Linkage::External,
    )?;
    let function = ir.resolve(f)?;
    let entry = function.append_basic_block(&mut key, "entry")?;
    let source: FloatValue<'_, f32, _> = function.param(0)?.try_into()?;
    let flags = FastMathFlags::NO_NANS | FastMathFlags::NO_SIGNED_ZEROS;
    let builder = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(entry)?
        .with_fast_math_flags(flags);
    let Emission::Reused(folded) = builder.fp_neg_outcome(1_f32)? else {
        panic!("constant fneg folds");
    };
    assert_eq!(
        builder.resolve(folded)?.as_erased(),
        ty.const_float(-1.0).as_erased()
    );
    assert_eq!(builder.insert_block().instruction_count()?, 0);
    let Emission::Inserted(id) = builder.fp_neg_outcome(source)? else {
        panic!("argument negation");
    };
    let (operand, result) = observe(ir, id)?;
    assert_eq!(operand, source);
    assert_eq!(result.id(), id.result_id());
    builder.ret(id.result_id())?;

    let module = module.verify()?;
    let (_, result) = observe(&module, id)?;
    let typed: FloatValue<'_, f32, _, ReadOnly> = module.resolve(id.result_id())?;
    assert_eq!(result, typed);
    let kind = module.resolve(id)?.as_view().kind().expect("instruction");
    assert!(kind.as_binary_op().is_none());
    let InstructionKind::Fneg(ScalarOrVector::Scalar(neg)) = kind else {
        panic!("scalar fneg");
    };
    assert_eq!(neg.fast_math_flags(), flags);
    assert!(neg.try_shape::<f64>().is_none());
    assert_eq!(neg.try_shape::<f32>().expect("float").id(), id);
    let other = Module::dynamic("other")?;
    assert!(matches!(other.resolve(id), Err(IrError::ForeignValueId)));
    Ok(())
}
