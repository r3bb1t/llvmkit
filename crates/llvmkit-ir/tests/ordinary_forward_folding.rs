//! LLVM's local forward operand is an Argument. llvmkit stores a placeholder
//! in its constant arena. Neither provides evidence for a fold.

use llvmkit_ir::instr_types::CastOpcode;
use llvmkit_ir::{
    BinaryOpcode, BuilderError, ConstantExprFlags, ConstantExprOpcode, ConstantFolder, DynBrand,
    FastMathFlags, InstructionView, IntValue, IrBuilder, IrBuilderFolder, IrError, IrResult,
    Linkage, Module, OverflowFlags, Type, Value, constant_fold_binary_instruction,
    constant_fold_extract_value_instruction, constant_fold_instruction,
};

/// llvmkit-specific analogue of llvm/lib/AsmParser/LLParser.cpp
/// LLParser::PerFunctionState::getVal and llvm/include/llvm/IR/ConstantFolder.h
/// ConstantFolder::FoldNoWrapBinOp. A local may resolve to an argument, so
/// even a fold which would retain the placeholder inside an expression is wrong.
#[test]
fn arithmetic_keeps_forward_uses_replaceable_by_arguments() -> IrResult<()> {
    let mut module = Module::dynamic("arithmetic")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let f = ir.resolve(
        layout
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?,
    )?;
    let (param,) = f.params();
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let operand = IntValue::<i32, _>::try_from(pending.as_value())?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let sum = builder.int_add(operand, 9_i32, "sum")?;
    builder.int_and(operand, 0_i32, "masked")?;
    builder.ret(sum)?;
    assert_eq!(pending.as_value().num_uses()?, 2);
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    pending.replace_all_uses_with(&mut layout, param.as_erased())?;
    let output = module.verify()?.to_string();
    assert!(output.contains("%sum = add i32 %0, 9"), "{output}");
    assert!(output.contains("%masked = and i32 %0, 0"), "{output}");
    Ok(())
}

/// llvmkit-specific guard on llvm/lib/IR/ConstantFold.cpp
/// ConstantFoldSelectInstruction and ConstantFoldExtractValueInstruction.
/// The unchosen arm and even a sibling field remain real uses until resolution.
#[test]
fn unused_arms_and_fields_cannot_hide_a_forward_reference() -> IrResult<()> {
    let mut module = Module::dynamic("aggregate")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let f = layout.globals().add_function_dyn(
        "f",
        ir.function_type_no_parameters(ty)?,
        Linkage::External,
    )?;
    let entry = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let seven = ty.const_int(7).as_constant();
    let pair = ir
        .array_type_n::<i32, 2>()
        .const_array(layout.constants(), [seven, pending.as_constant()])?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let cond = ir.bool_type().const_int(true);
    let selected = builder.select_erased(cond, seven, pending.as_value(), "selected")?;
    builder.extract_value(pair, [0], "field")?;
    let folded = builder.select_erased(cond, seven, ty.const_zero(), "folded")?;
    assert_eq!(ir.resolve(folded)?, seven.as_erased());
    builder.ret(selected)?;
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    let select = InstructionView::try_from(ir.resolve(selected)?)?;
    assert!(constant_fold_instruction(&mut layout, &select)?.is_none());
    pending.replace_all_uses_with(&mut layout, ty.const_zero().as_erased())?;
    assert_eq!(
        constant_fold_instruction(&mut layout, &select)?,
        Some(seven)
    );
    let output = module.verify()?.to_string();
    assert!(
        output.contains("%field = extractvalue [2 x i32] [i32 7, i32 0], 0"),
        "{output}"
    );
    Ok(())
}

/// llvmkit-specific guard on llvm/lib/IR/ConstantFold.cpp
/// ConstantFoldBinaryInstruction. Poison normally absorbs an add. A pending
/// operand must be resolved first, even when the caller requests a ConstantExpr.
#[test]
fn eager_constant_folds_preserve_pending_operands() -> IrResult<()> {
    let mut module = Module::dynamic("expression")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let poison = ty.as_type().poison().as_constant();
    let expr = layout.constants().constant_expr(
        ty.as_type(),
        ConstantExprOpcode::Add,
        [pending.as_value(), poison.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    layout.globals().add_global("g", expr)?;
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    pending.replace_all_uses_with(&mut layout, ty.const_zero().as_erased())?;
    assert!(
        module
            .verify()?
            .to_string()
            .contains("@g = global i32 poison")
    );
    Ok(())
}

/// llvmkit-specific direct entry points for llvm/include/llvm/IR/ConstantFolder.h
/// ConstantFolder::FoldSelect and llvm/lib/IR/ConstantFold.cpp
/// ConstantFoldExtractValueInstruction and ConstantFoldBinaryInstruction.
#[test]
fn direct_folders_decline_incomplete_constants() -> IrResult<()> {
    let mut module = Module::dynamic("direct")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let zero = ty.const_zero().as_constant();
    let pair = ir
        .array_type_n::<i32, 2>()
        .const_array(layout.constants(), [zero, pending.as_constant()])?;
    assert!(constant_fold_extract_value_instruction(pair.as_constant(), &[0]).is_none());
    assert!(
        constant_fold_binary_instruction(
            &mut layout,
            BinaryOpcode::Add,
            pending.as_constant(),
            zero
        )?
        .is_none()
    );
    assert!(
        ConstantFolder
            .fold_select_dyn(
                layout.fold_writer(),
                ir.bool_type().const_int(true).as_erased(),
                zero.as_erased(),
                pending.as_value()
            )?
            .is_none()
    );
    assert!(!pair.as_erased().has_uses()?);
    Ok(())
}

struct Substitute<'ctx>(Value<'ctx, DynBrand>);

impl<'ctx> IrBuilderFolder<'ctx, DynBrand> for Substitute<'ctx> {
    fn fold_no_wrap_bin_op_dyn(
        &self,
        _: llvmkit_ir::FoldWriter<'_, DynBrand>,
        _: BinaryOpcode,
        _: Value<'ctx, DynBrand>,
        _: Value<'ctx, DynBrand>,
        _: OverflowFlags,
    ) -> IrResult<Option<Value<'ctx, DynBrand>>> {
        Ok(Some(self.0))
    }

    fn fold_bin_op_fmf_dyn(
        &self,
        _: llvmkit_ir::FoldWriter<'_, DynBrand>,
        _: BinaryOpcode,
        _: Value<'ctx, DynBrand>,
        _: Value<'ctx, DynBrand>,
        _: FastMathFlags,
    ) -> IrResult<Option<Value<'ctx, DynBrand>>> {
        Ok(Some(self.0))
    }

    fn fold_cast_dyn(
        &self,
        _: llvmkit_ir::FoldWriter<'_, DynBrand>,
        _: CastOpcode,
        _: Value<'ctx, DynBrand>,
        _: Type<'ctx, DynBrand>,
    ) -> IrResult<Option<Value<'ctx, DynBrand>>> {
        Ok(Some(self.0))
    }
}

/// llvmkit-specific custom extension of llvm/include/llvm/IR/IRBuilder.h
/// IRBuilderBase::CreateAdd. A custom answer cannot bypass forward resolution.
#[test]
fn custom_folder_cannot_consume_a_forward_operand() -> IrResult<()> {
    let mut module = Module::dynamic("custom-input")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let f = ir.resolve(
        layout
            .globals()
            .add_typed_function::<i32, (), _>("f", Linkage::External)?,
    )?;
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let operand = IntValue::<i32, _>::try_from(pending.as_value())?;
    let builder = IrBuilder::with_folder(&mut layout, Substitute(ty.const_zero().as_erased()))
        .try_position_at_end(entry)?;
    let sum = builder.int_add(operand, 9_i32, "sum")?;
    let folded = builder.int_add(1_i32, 2_i32, "folded")?;
    assert_eq!(ir.resolve(folded)?.as_erased(), ty.const_zero().as_erased());
    builder.ret(sum)?;
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    pending.replace_all_uses_with(&mut layout, ty.const_int(5).as_erased())?;
    assert!(module.verify()?.to_string().contains("%sum = add i32 5, 9"));
    Ok(())
}

/// llvmkit-specific custom substitutions for llvm/include/llvm/IR/IRBuilder.h
/// IRBuilderBase::CreateAdd and IRBuilderBase::CreateCast. The open CFG is
/// irrelevant to a constant with an unresolved descendant.
#[test]
fn ordinary_integer_and_cast_folds_reject_nested_substitutions() -> IrResult<()> {
    let mut module = Module::dynamic("custom-integer")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let f = ir.resolve(
        layout
            .globals()
            .add_typed_function::<i32, (), _>("f", Linkage::External)?,
    )?;
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let expr = layout.constants().constant_expr(
        ty.as_type(),
        ConstantExprOpcode::Add,
        [pending.as_value(), ty.const_int(1).as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let builder = IrBuilder::with_folder(&mut layout, Substitute(expr.as_erased()))
        .try_position_at_end(entry)?;
    assert!(matches!(
        builder.int_add(1_i32, 2_i32, "sum"),
        Err(IrError::Builder(BuilderError::OperandUnavailable))
    ));
    assert!(matches!(
        builder.zext(1_i8, ty, "cast"),
        Err(IrError::Builder(BuilderError::OperandUnavailable))
    ));
    assert_eq!(builder.insert_block().instruction_count()?, 0);
    builder.ret(0_i32)?;
    module.verify().map(|_| ())
}

/// llvmkit-specific custom substitutions for llvm/include/llvm/IR/IRBuilder.h
/// IRBuilderBase::CreateFAdd and IRBuilderBase::CreateCast.
#[test]
fn ordinary_floating_point_folds_reject_pending_substitutions() -> IrResult<()> {
    let mut module = Module::dynamic("custom-float")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.f32_type();
    let f = ir.resolve(
        layout
            .globals()
            .add_typed_function::<f32, (), _>("f", Linkage::External)?,
    )?;
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let builder = IrBuilder::with_folder(&mut layout, Substitute(pending.as_value()))
        .try_position_at_end(entry)?;
    assert!(matches!(
        builder.fp_add(1_f32, 2_f32, "sum"),
        Err(IrError::Builder(BuilderError::OperandUnavailable))
    ));
    assert!(matches!(
        builder.ui_to_fp(1_i32, ty, "cast"),
        Err(IrError::Builder(BuilderError::OperandUnavailable))
    ));
    assert_eq!(builder.insert_block().instruction_count()?, 0);
    builder.ret(0_f32)?;
    module.verify().map(|_| ())
}

/// llvmkit-specific guard for llvm/lib/Analysis/ConstantFolding.cpp
/// llvm::ConstantFoldBinaryOpOperands and llvm::ConstantFoldLoadFromConst.
/// A fold cannot discard a pending operand or skip a pending sibling field.
#[test]
fn analysis_operands_wait_for_resolution() -> IrResult<()> {
    use llvmkit_ir::{
        ApInt, DataLayout, constant_fold_binary_op_operands, constant_fold_load_from_const,
    };

    let mut module = Module::dynamic("analysis")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let poison = ty.as_type().poison().as_constant();
    let dl = DataLayout::default();
    let pair = ir
        .array_type_n::<i32, 2>()
        .const_array(layout.constants(), [poison, pending.as_constant()])?;
    assert!(
        constant_fold_binary_op_operands(
            &mut layout,
            BinaryOpcode::Add,
            pending.as_constant(),
            poison,
            &dl
        )?
        .is_none()
    );
    assert!(
        constant_fold_load_from_const(
            &mut layout,
            pair.as_constant(),
            ty.as_type(),
            ApInt::zero(64),
            &dl
        )?
        .is_none()
    );
    assert_eq!(
        constant_fold_binary_op_operands(
            &mut layout,
            BinaryOpcode::Add,
            ty.const_zero().as_constant(),
            poison,
            &dl
        )?,
        Some(poison)
    );
    Ok(())
}

/// llvmkit-specific writer check on llvm/lib/IR/ConstantFold.cpp
/// ConstantFoldInsertValueInstruction and llvm/lib/IR/Constants.cpp
/// Constant::getAllOnesValue and ConstantExpr::getGetElementPtr.
/// Read handles identify inputs. A separate writer owns the reverse uses.
#[test]
fn materializing_folds_require_the_inputs_writer_even_on_cache_hits() -> IrResult<()> {
    use llvmkit_ir::constant_fold_insert_value_instruction;

    let mut foreign = Module::dynamic("foreign")?;
    let mut wrong = foreign.layout_token();
    let mut owner = Module::dynamic("owner")?;
    let mut key = owner.layout_token();
    let ir = key.module();
    let pair = ir
        .array_type_n::<i32, 2>()
        .const_array(key.constants(), [1_i32, 2_i32])?;
    let global = key.globals().add_global("pair", pair)?;
    let view = ir.as_view();
    let address = view.resolve(global)?;
    let stored = address.initializer()?.expect("initialized pair");
    let scalar = view.i32_type().const_int(3_i32).as_constant();
    let vector = view.vector_type_n::<i32, 2>().as_type();
    let ones = view.i32_type().const_all_ones();

    for before in [0, 1] {
        assert!(matches!(
            constant_fold_insert_value_instruction(&mut wrong, stored, scalar, &[0]),
            Err(IrError::ForeignLayoutToken)
        ));
        assert!(matches!(
            vector.all_ones_value(&mut wrong),
            Err(IrError::ForeignLayoutToken)
        ));
        assert!(matches!(
            wrong.globals().ptr_offset(global, 8),
            Err(IrError::ForeignValueId)
        ));
        assert_eq!(scalar.as_erased().num_uses()?, before);
        assert_eq!(address.as_erased().num_uses()?, before);
        assert_eq!(ones.as_erased().num_uses()?, before);
        let fresh = constant_fold_insert_value_instruction(&mut key, stored, scalar, &[0])?
            .expect("insertvalue folds with the owner's writer");
        assert_eq!(fresh.aggregate_element(0), Some(scalar));
        assert!(vector.all_ones_value(&mut key)?.is_some());
        key.globals().ptr_offset(global, 8)?;
        assert_eq!(scalar.as_erased().num_uses()?, 1);
        assert_eq!(address.as_erased().num_uses()?, 1);
        assert_eq!(ones.as_erased().num_uses()?, 1);
    }
    Ok(())
}

/// llvmkit-specific writer check on llvm/include/llvm/IR/ConstantFolder.h
/// ConstantFolder::FoldInsertValue. Checking the operands against each other
/// cannot establish that their module owns the writer.
#[test]
fn a_direct_hook_rejects_another_modules_writer_before_adding_uses() -> IrResult<()> {
    let mut foreign = Module::dynamic("foreign")?;
    let mut wrong = foreign.layout_token();
    let mut owner = Module::dynamic("owner")?;
    let mut key = owner.layout_token();
    let ir = key.module();
    let array = ir
        .array_type_n::<i32, 2>()
        .const_array(key.constants(), [1_i32, 2_i32])?;
    let scalar = ir.i32_type().const_int(3_i32).as_erased();
    let insert =
        |writer| ConstantFolder.fold_insert_value_dyn(writer, array.as_erased(), scalar, &[0]);
    assert!(matches!(
        insert(wrong.fold_writer()),
        Err(IrError::ForeignValueId)
    ));
    assert_eq!(scalar.num_uses()?, 0);
    assert!(insert(key.fold_writer())?.is_some());
    assert_eq!(scalar.num_uses()?, 1);
    Ok(())
}

struct CompareSubstitute<'ctx>(Value<'ctx, DynBrand>);

impl<'ctx> IrBuilderFolder<'ctx, DynBrand> for CompareSubstitute<'ctx> {
    fn fold_cmp_dyn(
        &self,
        _: llvmkit_ir::FoldWriter<'_, DynBrand>,
        _: llvmkit_ir::CmpPredicate,
        _: Value<'ctx, DynBrand>,
        _: Value<'ctx, DynBrand>,
    ) -> IrResult<Option<Value<'ctx, DynBrand>>> {
        Ok(Some(self.0))
    }
}

/// llvmkit-specific extension of llvm/include/llvm/IR/IRBuilderFolder.h
/// IRBuilderFolder::FoldCmp. A foreign i32 must fail owner admission before
/// the builder asks whether the result has type i1.
#[test]
fn comparison_substitutions_check_the_owner_before_the_width() -> IrResult<()> {
    let foreign = Module::dynamic("foreign")?;
    let answer = foreign.i32_type().const_int(1_i32).as_erased();
    let mut owner = Module::dynamic("owner")?;
    let mut key = owner.layout_token();
    let ir = key.module();
    let function = ir.resolve(
        key.globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?,
    )?;
    let entry = function.append_basic_block(&mut key, "entry")?;
    let builder =
        IrBuilder::with_folder(&mut key, CompareSubstitute(answer)).try_position_at_end(entry)?;
    assert!(matches!(
        builder.icmp_eq(1_i32, 2_i32, "cmp"),
        Err(IrError::ForeignValueId)
    ));
    let null = ir.ptr_type_in::<0>().const_null();
    assert!(matches!(
        builder.pointer_cmp(llvmkit_ir::IntPredicate::Eq, null, null, "ptr"),
        Err(IrError::ForeignValueId)
    ));
    assert_eq!(builder.insert_block().instruction_count()?, 0);
    builder.ret_void()?;
    owner.verify().map(|_| ())
}

/// llvmkit-specific admission before llvm/lib/IR/Constants.cpp
/// DSOLocalEquivalent::get, NoCFIValue::get and ConstantArray::get.
/// Dynamic modules may assign the same slots to different functions.
#[test]
fn constant_constructors_admit_the_owner_before_publishing_uses() -> IrResult<()> {
    let mut left = Module::dynamic("left")?;
    let mut right = Module::dynamic("right")?;
    let mut local = left.layout_token();
    let mut other = right.layout_token();
    let left_ir = local.module();
    let right_ir = other.module();
    let here = local
        .globals()
        .add_typed_function::<(), (), _>("here", Linkage::External)?;
    let there = other
        .globals()
        .add_typed_function::<(), (), _>("there", Linkage::External)?;
    let target = left_ir.resolve(here)?.as_function().as_dyn();
    let foreign = right_ir.resolve(there)?.as_function().as_dyn();
    assert!(matches!(
        local.constants().no_cfi(foreign),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        local.constants().dso_local_equivalent(foreign),
        Err(IrError::ForeignValueId)
    ));
    assert!(!target.as_erased().has_uses()?);
    assert!(!foreign.as_erased().has_uses()?);

    let ty = left_ir.array_type_n::<i32, 1>();
    let scalar = left_ir.i32_type().const_int(7_i32);
    let read = std::cell::Cell::new(false);
    let values = std::iter::once_with(|| {
        read.set(true);
        scalar
    });
    assert!(matches!(
        ty.const_array(other.constants(), values),
        Err(IrError::ForeignType)
    ));
    assert!(!read.get());
    assert!(!scalar.as_erased().has_uses()?);
    let first = ty.const_array(local.constants(), [scalar])?;
    assert_eq!(scalar.as_erased().num_uses()?, 1);
    let second = ty.const_array(local.constants(), [scalar])?;
    assert_eq!(first.as_erased(), second.as_erased());
    assert_eq!(scalar.as_erased().num_uses()?, 1);
    assert!(matches!(
        ty.const_array(other.constants(), [scalar]),
        Err(IrError::ForeignType)
    ));
    let _wrapper = local.constants().no_cfi(target)?;
    let _equivalent = local.constants().dso_local_equivalent(target)?;
    assert_eq!(target.as_erased().num_uses()?, 2);
    Ok(())
}

/// llvmkit-specific disjoint permissions for emission and operand construction
/// in llvm/lib/AsmParser/LLParser.cpp LLParser::parseFunctionBody.
#[test]
fn function_body_requires_its_own_operand_writer_to_finish() -> IrResult<()> {
    let mut left = Module::dynamic("left")?;
    let mut right = Module::dynamic("right")?;
    let mut key = left.layout_token();
    let mut other = right.layout_token();
    let ir = key.module();
    let there = other.module();
    let home_id = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let away_id = other
        .globals()
        .add_typed_function::<(), (), _>("g", Linkage::External)?;
    let home = ir.resolve(home_id)?.as_function().as_dyn();
    let away = there.resolve(away_id)?.as_function().as_dyn();
    let llvmkit_ir::FunctionWriters {
        mut body,
        mut operands,
    } = key.into_function_body(home)?;
    let mut writers = body.writers();
    let entry = writers.declarations.append("entry")?;
    let builder = writers.emission.at_end(entry)?;
    let scalar = ir.i32_type().const_int(7_i32);
    let aggregate = ir
        .array_type_n::<i32, 1>()
        .const_array(operands.constants(), [scalar])?;
    assert_eq!(scalar.as_erased().num_uses()?, 1);
    builder.ret_void()?;
    let mut key = body.finish(operands)?;
    let again = ir
        .array_type_n::<i32, 1>()
        .const_array(key.constants(), [scalar])?;
    assert_eq!(again.as_erased(), aggregate.as_erased());

    let llvmkit_ir::FunctionWriters { body, operands } = key.into_function_body(home)?;
    let llvmkit_ir::FunctionWriters {
        body: foreign_body,
        operands: foreign_operands,
    } = other.into_function_body(away)?;
    assert!(matches!(
        body.finish(foreign_operands),
        Err(IrError::ForeignLayoutToken)
    ));
    assert!(matches!(
        foreign_body.finish(operands),
        Err(IrError::ForeignLayoutToken)
    ));
    Ok(())
}

/// llvmkit-specific. LLVM ConstantFoldBinaryInstruction and
/// ConstantFoldBinaryOpOperands require live inputs. A pending parser use
/// still suppresses folding. A consumed placeholder or rebuilt vector has
/// lost its identity, independent of the operand position.
#[test]
fn folding_distinguishes_pending_and_retired_inputs_in_either_position() -> IrResult<()> {
    use llvmkit_ir::{
        DataLayout, constant_fold_binary_op_operands, constant_fold_extract_element_instruction,
    };

    let mut module = Module::dynamic("operands")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let forward = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let pending = forward.as_constant();
    let zero = ty.const_zero().as_constant();
    let vector = ir
        .vector_type_n::<i32, 2>()
        .const_vector(layout.constants(), [zero, pending])?
        .as_constant();
    let dl = DataLayout::default();
    for (lhs, rhs) in [(pending, zero), (zero, pending)] {
        assert!(
            constant_fold_binary_instruction(&mut layout, BinaryOpcode::Add, lhs, rhs)?.is_none()
        );
        assert!(
            constant_fold_binary_op_operands(&mut layout, BinaryOpcode::Add, lhs, rhs, &dl)?
                .is_none()
        );
    }
    assert!(constant_fold_extract_element_instruction(&mut layout, vector, zero)?.is_none());
    // Incomplete IR still exposes its actual, pending element for inspection.
    let splat = ir
        .vector_type_n::<i32, 2>()
        .const_splat(layout.constants(), pending)?
        .as_constant();
    assert_eq!(splat.splat_value(false), Some(pending));
    assert_eq!(vector.aggregate_element(1), Some(pending));
    forward.replace_all_uses_with(&mut layout, zero.as_erased())?;
    assert!(vector.aggregate_element(1).is_none());
    assert!(splat.splat_value(false).is_none());
    for (lhs, rhs) in [(pending, zero), (zero, pending)] {
        assert!(matches!(
            constant_fold_binary_instruction(&mut layout, BinaryOpcode::Add, lhs, rhs),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(
            constant_fold_binary_op_operands(&mut layout, BinaryOpcode::Add, lhs, rhs, &dl),
            Err(IrError::ErasedValueId)
        ));
    }
    assert!(matches!(
        constant_fold_extract_element_instruction(&mut layout, vector, zero),
        Err(IrError::ErasedValueId)
    ));
    Ok(())
}

/// llvmkit-specific lifetime check for llvm/lib/Analysis/ConstantFolding.cpp
/// ConstantFoldConstant. LLVM deletes a sentinel after Value::doRAUW. The
/// retained handles of both the sentinel and its old vector must stop folding.
#[test]
fn analysis_preserves_pending_constants_and_refuses_retired_ones() -> IrResult<()> {
    use llvmkit_ir::{DataLayout, constant_fold_constant, shufflevector_mask_from_constant};

    let mut module = Module::dynamic("fold-retired")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let forward = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let pending = forward.as_constant();
    let zero = ty.const_zero().as_constant();
    let vector = ir.vector_type_n::<i32, 2>();
    let mask = vector
        .const_vector(layout.constants(), [zero, pending])?
        .as_constant();
    let dl = DataLayout::default();
    for incomplete in [pending, mask] {
        assert_eq!(
            constant_fold_constant(&mut layout, incomplete, &dl, None)?,
            incomplete
        );
    }
    assert!(shufflevector_mask_from_constant(mask).is_none());
    let one = ty.const_int(1_i32).as_constant();
    forward.replace_all_uses_with(&mut layout, one.as_erased())?;
    for retired in [pending, mask] {
        assert!(matches!(
            constant_fold_constant(&mut layout, retired, &dl, None),
            Err(IrError::ErasedValueId)
        ));
    }
    assert!(shufflevector_mask_from_constant(mask).is_none());
    let live = vector
        .const_vector(layout.constants(), [zero, one])?
        .as_constant();
    assert_eq!(constant_fold_constant(&mut layout, live, &dl, None)?, live);
    assert!(shufflevector_mask_from_constant(live).is_some());
    Ok(())
}

/// llvmkit-specific. ConstantFoldInstruction in llvm/lib/Analysis/ConstantFolding.cpp
/// checks all operands before recursively folding any of them. A local
/// forward reference in the second arm of a select must prevent even the
/// first arm's GEP canonicalization from registering new reverse uses.
#[test]
fn incomplete_analysis_fold_keeps_prior_constant_uses() -> IrResult<()> {
    use llvmkit_ir::analysis::constant_folding::constant_fold_instruction as analysis_fold;
    use llvmkit_ir::{ConstantExprOptions, DataLayout, GepNoWrapFlags, NoFolder, module_new};

    let mut module = module_new!("fold-before-admission")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let i32_ty = ir.i32_type();
    let ptr_ty = ir.ptr_type_in::<0>();
    let global_id = layout
        .globals()
        .add_global_constant("g", i32_ty.const_zero())?;
    let global = ir.resolve(global_id)?.as_global_constant_ptr();
    let gep = layout.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [
            global.as_erased(),
            ir.i64_type().const_int(1_i64).as_erased(),
        ],
        [],
        [],
        ConstantExprOptions::new()
            .source_ty(i32_ty.as_type())
            .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS)),
    )?;
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(ptr_ty.as_type())?;
    let function = layout.globals().add_function_dyn(
        "f",
        ir.function_type_no_parameters(ptr_ty)?,
        Linkage::External,
    )?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::with_folder(&mut layout, NoFolder).position_at_end(entry)?;
    let select_id = builder.select_erased(
        ir.bool_type().const_int(true),
        gep,
        pending.as_value(),
        "selected",
    )?;
    builder.ret(select_id)?;
    let select = InstructionView::try_from(ir.resolve(select_id)?)?;
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let prior_uses = global.as_erased().num_uses()?;
    assert!(analysis_fold(&mut layout, &select, &dl, None)?.is_none());
    assert_eq!(global.as_erased().num_uses()?, prior_uses);

    pending.replace_all_uses_with(&mut layout, ptr_ty.const_null().as_erased())?;
    let folded = analysis_fold(&mut layout, &select, &dl, None)?.expect("resolved select folds");
    assert_eq!(global.as_erased().num_uses()?, prior_uses + 1);
    assert_eq!(
        folded.to_string(),
        "ptr getelementptr inbounds (i8, ptr @g, i64 4)"
    );
    module.verify()?;
    Ok(())
}

/// llvmkit-specific. ConstantFoldInstruction in llvm/lib/Analysis/ConstantFolding.cpp
/// checks every actual operand. A call's bundle still owns uses even though
/// only the call arguments are passed to the target-library fold.
#[test]
fn analysis_libcall_fold_waits_for_nested_bundle_operands() -> IrResult<()> {
    use llvmkit_ir::analysis::constant_folding::{
        constant_fold_inst_operands as fold_with_operands,
        constant_fold_instruction as analysis_fold,
    };
    use llvmkit_ir::{
        CallSiteConfig, DataLayout, FoldNonDeterminism, NoFolder, OperandBundleDef,
        OperandBundleTag, TargetLibraryInfo, module_new,
    };

    let mut module = module_new!("fold-bundle-admission")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let callee = layout
        .globals()
        .add_typed_function::<f64, (f64,), _>("sqrt", Linkage::External)?;
    let caller = layout
        .globals()
        .add_typed_function::<f64, (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(caller)?
        .append_basic_block(&mut layout, "entry")?;
    let i32_ty = ir.i32_type();
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(i32_ty.as_type())?;
    let nested = layout.constants().constant_expr(
        i32_ty.as_type(),
        ConstantExprOpcode::Add,
        [pending.as_value(), i32_ty.const_int(1_i32).as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let bundle = OperandBundleDef::new(OperandBundleTag::Custom("annotation".to_owned()), [nested]);
    let builder = IrBuilder::with_folder(&mut layout, NoFolder).position_at_end(entry)?;
    let call_id = builder.call_with_config(
        callee,
        (4.0_f64,),
        CallSiteConfig::new("root").operand_bundles([bundle]),
    )?;
    let call = builder.resolve(call_id)?;
    builder.ret(call.result())?;
    let call = call.as_call_inst().as_view();
    let dl = DataLayout::default();
    let tli = TargetLibraryInfo::default();
    let arg = ir.f64_type().const_double(4.0).as_constant();

    assert!(analysis_fold(&mut layout, &call, &dl, Some(&tli))?.is_none());
    assert!(
        fold_with_operands(
            &mut layout,
            &call,
            &[arg],
            &dl,
            Some(&tli),
            FoldNonDeterminism::Allow,
        )?
        .is_none()
    );

    pending.replace_all_uses_with(&mut layout, i32_ty.const_int(6_i32).as_erased())?;
    let expected = Some(ir.f64_type().const_double(2.0).as_constant());
    assert_eq!(
        analysis_fold(&mut layout, &call, &dl, Some(&tli))?,
        expected
    );
    assert_eq!(
        fold_with_operands(
            &mut layout,
            &call,
            &[arg],
            &dl,
            Some(&tli),
            FoldNonDeterminism::Allow,
        )?,
        expected
    );
    let output = module.verify()?.to_string();
    assert!(output.contains("\"annotation\"(i32 7)"), "{output}");
    Ok(())
}
