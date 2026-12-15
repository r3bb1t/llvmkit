//! IrBuilder folder strategy tests.
//!
//! Source-derived folder behavior from `llvm/include/llvm/IR/ConstantFolder.h`,
//! `llvm/include/llvm/IR/IRBuilder.h`, and `llvm/include/llvm/IR/NoFolder.h`,
//! plus exact `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, NoFolderNames)`.

use llvmkit_ir::DataLayout;
use llvmkit_ir::ShuffleMaskElem;
use llvmkit_ir::instr_types::CastOpcode;
use llvmkit_ir::{
    BinaryIntrinsic, BinaryOpcode, CastKind, Constant, ConstantFloatValue, ConstantFolder,
    ConstantIntValue, Dyn, ExactFlags, GepNoWrapFlags, IcmpKind, InstructionKind, InstructionView,
    IntDyn, IntPredicate, IntValue, IntValueId, IntWidth, IrBuilder, IrBuilderFolder, IrError,
    IrResult, Linkage, ModuleBrand, MulFlags, NoFolder, OverflowFlags, PointerValue, ShlFlags,
    Type, UdivFlags, Value, constant_fold_binary_instruction, module_new,
};
use llvmkit_ir::{VectorType, lanes};
use llvmkit_macros::Branded;

/// `IRBuilderTest::NoFolderNames` exercises `IRBuilder<NoFolder>`. At a
/// protected position this folder must also emit an unnamed add for literals.
#[test]
fn protected_no_folder_add_emits_for_literals() -> IrResult<()> {
    let mut module = module_new!("protected-no-folder")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let function = key
        .globals()
        .add_typed_function::<i32, (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut key, "entry")?;
    let mut builder = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let sum = builder.with_position(|emit| Ok(emit.int_add(i32::MAX, 1u32)?.id()))?;
    let value = ir.resolve(sum)?.as_erased();
    assert_eq!(
        InstructionView::try_from(value)?.opcode(),
        llvmkit_ir::instr_types::Opcode::Add
    );
    assert!(value.name().is_none());
    builder.ret(sum)?;
    assert!(
        module
            .verify()?
            .to_string()
            .contains("add i32 2147483647, 1")
    );
    Ok(())
}

#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
enum FolderReturn<'ctx, B: ModuleBrand> {
    Value(Value<'ctx, B>),
    NoWrapCall {
        opcode: BinaryOpcode,
        has_nuw: bool,
        has_nsw: bool,
        value: Value<'ctx, B>,
    },
}

#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
struct ReturningFolder<'ctx, B: ModuleBrand> {
    result: FolderReturn<'ctx, B>,
}

impl<'ctx, B: ModuleBrand> ReturningFolder<'ctx, B> {
    fn fold(&self) -> Option<Value<'ctx, B>> {
        match self.result {
            FolderReturn::Value(value) => Some(value),
            FolderReturn::NoWrapCall { .. } => None,
        }
    }
}

/// Only the two hooks exercised by this file's tests need a real body;
/// every other hook keeps the trait's default "decline to fold" (the
/// erased `*_dyn` hooks all default to `Ok(None)`, and the typed hooks
/// default-delegate to them), matching upstream `IRBuilderFolder.h`'s
/// posture that a custom folder overrides only what it cares about.
impl<'ctx, B: ModuleBrand + 'ctx> IrBuilderFolder<'ctx, B> for ReturningFolder<'ctx, B> {
    fn fold_bin_op_dyn(
        &self,
        _: llvmkit_ir::FoldWriter<'_, B>,
        _opcode: BinaryOpcode,
        _lhs: Value<'ctx, B>,
        _rhs: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        Ok(self.fold())
    }

    fn fold_no_wrap_bin_op_dyn(
        &self,
        _: llvmkit_ir::FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        _lhs: Value<'ctx, B>,
        _rhs: Value<'ctx, B>,
        flags: OverflowFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        match self.result {
            FolderReturn::NoWrapCall {
                opcode: expected_opcode,
                has_nuw: expected_nuw,
                has_nsw: expected_nsw,
                value,
            } if opcode == expected_opcode
                && flags.has_nuw() == expected_nuw
                && flags.has_nsw() == expected_nsw =>
            {
                Ok(Some(value))
            }
            _ => Ok(self.fold()),
        }
    }
}

/// llvmkit-specific subset of `ConstantFolder.h::CreateFNeg`: an all-constant
/// fneg is folded by the default folder and no instruction is inserted.
#[test]
fn constant_folder_folds_fneg_constant_without_instruction() -> Result<(), IrError> {
    let mut module = module_new!("folder-fneg")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type_no_parameters(f32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let result = b.fp_neg::<f32, _, _>(f32_ty.const_float(1.0), "n")?;

    let folded = ConstantFloatValue::<f32, _>::try_from(Constant::try_from(
        b.resolve(result)?.as_erased(),
    )?)?;
    assert!(folded.ap_float().is_exactly_value_f64(-1.0));
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolder.h::CreateUDiv`: all-constant
/// invalid integer divide folds to poison and no instruction is inserted.
#[test]
fn constant_folder_folds_udiv_by_zero_to_poison_without_instruction() -> Result<(), IrError> {
    let mut module = module_new!("folder-udiv")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let result = b.int_udiv::<i32, _, _, _>(i32_ty.const_int(42_i32), i32_ty.const_zero(), "q")?;

    assert_eq!(
        Constant::try_from(b.resolve(result)?.as_erased())?,
        i32_ty.as_type().poison().as_constant()
    );
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// Mirrors `llvm/include/llvm/IR/ConstantFolder.h::ConstantFolder::FoldExactBinOp`
/// — non-desirable exact binops delegate to the plain
/// `ConstantFoldBinaryInstruction` path, so exact `udiv` does not poison an
/// inexact all-constant quotient through `ConstantFolder`.
#[test]
fn constant_folder_exact_udiv_inexact_constants_match_upstream_plain_fold() -> Result<(), IrError> {
    let mut module = module_new!("folder-exact-udiv")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let result = b.int_udiv_with_flags::<i32, _, _, _>(
        i32_ty.const_int(7_i32),
        i32_ty.const_int(3_i32),
        UdivFlags::new().exact(),
        "q",
    )?;

    assert_eq!(
        Constant::try_from(b.resolve(result)?.as_erased())?,
        i32_ty.const_int(2_i32).as_constant()
    );
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// llvmkit-specific subset of `llvm/include/llvm/IR/ConstantFolder.h::FoldNoWrapBinOp`:
/// all-constant non-`ConstantExpr` `mul` delegates to
/// `llvm/lib/IR/ConstantFold.cpp::ConstantFoldBinaryInstruction`.
#[test]
fn constant_folder_no_wrap_mul_delegates_to_binary_constant_fold() -> Result<(), IrError> {
    let mut module = module_new!("folder-nowrap-mul")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let lhs = i32_ty.const_int(6_i32);
    let rhs = i32_ty.const_int(7_i32);
    let expected = constant_fold_binary_instruction(
        &mut key,
        BinaryOpcode::Mul,
        lhs.as_constant(),
        rhs.as_constant(),
    )?
    .expect("all-constant mul folds through ConstantFoldBinaryInstruction");
    let folded = ConstantFolder
        .fold_no_wrap_bin_op_dyn(
            key.fold_writer(),
            BinaryOpcode::Mul,
            lhs.as_erased(),
            rhs.as_erased(),
            OverflowFlags::new().nuw(),
        )?
        .expect("all-constant no-wrap mul folds");

    assert_eq!(Constant::try_from(folded)?, expected);
    Ok(())
}

/// llvmkit-specific subset of `llvm/include/llvm/IR/ConstantFolder.h::FoldNoWrapBinOp`:
/// all-constant non-`ConstantExpr` `shl` delegates to
/// `llvm/lib/IR/ConstantFold.cpp::ConstantFoldBinaryInstruction`.
#[test]
fn constant_folder_no_wrap_shl_delegates_to_binary_constant_fold() -> Result<(), IrError> {
    let mut module = module_new!("folder-nowrap-shl")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let lhs = i32_ty.const_int(1_i32);
    let rhs = i32_ty.const_int(3_i32);
    let expected = constant_fold_binary_instruction(
        &mut key,
        BinaryOpcode::Shl,
        lhs.as_constant(),
        rhs.as_constant(),
    )?
    .expect("all-constant shl folds through ConstantFoldBinaryInstruction");
    let folded = ConstantFolder
        .fold_no_wrap_bin_op_dyn(
            key.fold_writer(),
            BinaryOpcode::Shl,
            lhs.as_erased(),
            rhs.as_erased(),
            OverflowFlags::new().nuw().nsw(),
        )?
        .expect("all-constant no-wrap shl folds");

    assert_eq!(Constant::try_from(folded)?, expected);
    Ok(())
}

/// llvmkit-specific direct Rust hook coverage for
/// `llvm/include/llvm/IR/ConstantFolder.h::ConstantFolder::FoldNoWrapBinOp`
/// — the default folder does not prefilter opcodes before delegating
/// non-desirable all-constant binops to `ConstantFoldBinaryInstruction`
/// (`llvm/lib/IR/ConstantFold.cpp::ConstantFoldBinaryInstruction`).
#[test]
fn constant_folder_no_wrap_direct_hook_matches_upstream_for_xor_and_and() -> Result<(), IrError> {
    let mut module = module_new!("folder-nowrap-direct")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();

    let xor = ConstantFolder
        .fold_no_wrap_bin_op_dyn(
            key.fold_writer(),
            BinaryOpcode::Xor,
            i32_ty.const_int(5_i32).as_erased(),
            i32_ty.const_int(3_i32).as_erased(),
            OverflowFlags::new().nuw(),
        )?
        .expect("all-constant xor folds through direct no-wrap hook");
    let xor = ConstantIntValue::<IntDyn, _>::try_from(Constant::try_from(xor)?)?;
    assert_eq!(xor.ap_int(), i32_ty.const_int(6_i32).ap_int());

    let and = ConstantFolder
        .fold_no_wrap_bin_op_dyn(
            key.fold_writer(),
            BinaryOpcode::And,
            i32_ty.const_int(5_i32).as_erased(),
            i32_ty.const_zero().as_erased(),
            OverflowFlags::new().nuw().nsw(),
        )?
        .expect("all-constant and folds through direct no-wrap hook");
    let and = ConstantIntValue::<IntDyn, _>::try_from(Constant::try_from(and)?)?;
    assert_eq!(and.ap_int(), i32_ty.const_zero().ap_int());
    Ok(())
}

/// llvmkit-specific direct Rust hook coverage for
/// `llvm/include/llvm/IR/ConstantFolder.h::ConstantFolder::FoldBinaryIntrinsic`
/// — the default `ConstantFolder` declines intrinsic folding.
#[test]
fn constant_folder_binary_intrinsic_declines() -> Result<(), IrError> {
    let m = module_new!("folder-intrinsic")?;
    let i32_ty = m.i32_type();
    assert_eq!(
        ConstantFolder.fold_binary_intrinsic_dyn(
            BinaryIntrinsic::Umax,
            i32_ty.const_int(1_i32).as_erased(),
            i32_ty.const_int(2_i32).as_erased(),
            i32_ty.as_type(),
        )?,
        None
    );
    Ok(())
}

/// llvmkit-specific direct Rust hook coverage for
/// `llvm/include/llvm/IR/ConstantFolder.h::ConstantFolder::FoldGEP` lines
/// 107-118 and `Constants.cpp::ConstantExpr::getGetElementPtr`: a scalar
/// pointer plus vector index constructs a vector-of-pointer constant expr.
#[test]
fn constant_folder_vector_gep_nonzero_index_builds_vector_expr() -> Result<(), IrError> {
    let mut module = module_new!("folder-vector-gep")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let ptr_vec_ty = VectorType::of(m.ptr_type_in::<0>(), lanes::<2>());
    let index_ty = VectorType::of(i64_ty, lanes::<2>());
    let g = key.globals().add_global("g", i32_ty.const_zero())?;
    let index = index_ty.const_vector::<ConstantIntValue<'_, i64, _>, _>(
        key.constants(),
        [i64_ty.const_int(1_i64), i64_ty.const_int(2_i64)],
    )?;

    let folded = ConstantFolder
        .fold_gep_dyn(
            key.fold_writer(),
            i32_ty.as_type(),
            m.resolve(g)?.as_global_constant_ptr().as_erased(),
            &[index.as_erased()],
            GepNoWrapFlags::empty(),
        )?
        .expect("vector GEP constexpr constructed");
    let folded = Constant::try_from(folded)?;
    assert_eq!(folded.ty(), ptr_vec_ty.as_type());
    key.globals().add_global("gep", folded)?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "@gep = global <2 x ptr> getelementptr (i32, ptr @g, <2 x i64> <i64 1, i64 2>)"
        ),
        "{text}"
    );
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolder.h::FoldGEP`
/// and `Type.cpp::Type::isScalableTy`: scalable target extension source
/// element types are unsupported for GEP constant expressions.
#[test]
fn constant_folder_gep_declines_scalable_target_ext_source_type() -> Result<(), IrError> {
    let mut module = module_new!("folder-gep-scalable-target-ext")?;
    let mut key = module.layout_token();
    let m = key.module();
    let source_ty = m.target_ext_type(
        "aarch64.svcount",
        Vec::<Type<'_, _>>::new(),
        Vec::<u32>::new(),
    )?;
    let ptr = m.ptr_type_in::<0>().const_null().as_constant();

    assert_eq!(
        ConstantFolder.fold_gep_dyn(
            key.fold_writer(),
            source_ty.as_type(),
            ptr.as_erased(),
            &[],
            GepNoWrapFlags::empty(),
        )?,
        None
    );
    Ok(())
}

/// llvmkit-specific direct Rust hook coverage for
/// `llvm/include/llvm/IR/ConstantFolder.h::ConstantFolder::FoldShuffleVector`
/// and `Constants.cpp::ConstantExpr::getShuffleVector`: scalable
/// zero-mask shuffles build a scalable mask constant for the fallback constexpr.
///
/// **The operands used to be non-uniform** — `<i32 1, i32 2>` and
/// `<i32 3, i32 4>` — and the assertion pinned them in the printed text. That
/// is a shape LLVM cannot build (`ConstantVector::get` takes a fixed count) and
/// llvmkit's own `.ll` parser cannot read, so the test was holding the
/// divergence in place rather than catching it. `VectorType::const_vector` now
/// requires a scalable constant's lanes to agree; the operands are splats and
/// nothing else about the case moved.
#[test]
fn constant_folder_scalable_shuffle_builds_scalable_mask_expr() -> Result<(), IrError> {
    let mut module = module_new!("folder-scalable-shuffle")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let vec_ty = VectorType::scalable_of(i32_ty, lanes::<2>());
    let lhs = vec_ty.const_vector::<ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [i32_ty.const_int(1_i32), i32_ty.const_int(1_i32)],
    )?;
    let rhs = vec_ty.const_vector::<ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [i32_ty.const_int(3_i32), i32_ty.const_int(3_i32)],
    )?;

    let folded = ConstantFolder
        .fold_shuffle_vector_dyn(
            key.fold_writer(),
            lhs.as_erased(),
            rhs.as_erased(),
            &[ShuffleMaskElem::Lane(0), ShuffleMaskElem::Lane(0)],
        )?
        .expect("scalable zero-mask shuffle constexpr constructed");
    let folded = Constant::try_from(folded)?;
    assert_eq!(folded.ty(), vec_ty.as_type());
    key.globals().add_global("shuf", folded)?;
    let text = format!("{m}");
    assert!(
        text.contains("@shuf = global <vscale x 2 x i32> shufflevector (<vscale x 2 x i32> splat (i32 1), <vscale x 2 x i32> splat (i32 3), <vscale x 2 x i32> zeroinitializer)"),
        "{text}"
    );
    Ok(())
}

/// llvmkit-specific direct Rust hook coverage for
/// `llvm/lib/IR/Constants.cpp::ConstantExpr::getPointerCast` and
/// `getPointerBitCastOrAddrSpaceCast` plus
/// `llvm/lib/IR/Instructions.cpp::CastInst::castIsValid`:
/// same-address-space scalar pointer <-> fixed one-lane pointer-vector casts
/// use `bitcast`, not an invalid-cast diagnostic.
#[test]
fn constant_folder_pointer_cast_helpers_allow_one_lane_pointer_bitcasts() -> Result<(), IrError> {
    let mut module = module_new!("folder-ptr-one-lane-bitcast")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let vec_ptr_ty = VectorType::of(ptr_ty, lanes::<1>());
    let g = key.globals().add_global("g", i32_ty.const_zero())?;
    let scalar = m.resolve(g)?.as_global_constant_ptr();

    let to_vec = ConstantFolder
        .create_pointer_bitcast_or_addrspace_cast(key.fold_writer(), scalar, vec_ptr_ty.as_type())?
        .expect("scalar pointer to one-lane pointer vector folds");
    let to_vec_via_pointer_cast = ConstantFolder
        .create_pointer_cast(key.fold_writer(), scalar, vec_ptr_ty.as_type())?
        .expect("pointer cast helper uses bitcast for one-lane vector destination");

    let vector = vec_ptr_ty.const_vector::<Constant<'_, _>, _>(key.constants(), [scalar])?;
    let to_scalar = ConstantFolder
        .create_pointer_bitcast_or_addrspace_cast(
            key.fold_writer(),
            vector.as_constant(),
            ptr_ty.as_type(),
        )?
        .expect("one-lane pointer vector to scalar pointer folds");
    let to_scalar_via_pointer_cast = ConstantFolder
        .create_pointer_cast(key.fold_writer(), vector.as_constant(), ptr_ty.as_type())?
        .expect("pointer cast helper uses bitcast for scalar destination");

    key.globals()
        .add_global("to_vec", Constant::try_from(to_vec)?)?;
    key.globals()
        .add_global("to_vec_pc", Constant::try_from(to_vec_via_pointer_cast)?)?;
    key.globals()
        .add_global("to_scalar", Constant::try_from(to_scalar)?)?;
    key.globals().add_global(
        "to_scalar_pc",
        Constant::try_from(to_scalar_via_pointer_cast)?,
    )?;
    let text = format!("{m}");
    assert!(
        text.contains("@to_vec = global <1 x ptr> bitcast (ptr @g to <1 x ptr>)"),
        "{text}"
    );
    assert!(
        text.contains("@to_vec_pc = global <1 x ptr> bitcast (ptr @g to <1 x ptr>)"),
        "{text}"
    );
    assert!(
        text.contains("@to_scalar = global ptr bitcast (<1 x ptr> <ptr @g> to ptr)"),
        "{text}"
    );
    assert!(
        text.contains("@to_scalar_pc = global ptr bitcast (<1 x ptr> <ptr @g> to ptr)"),
        "{text}"
    );
    Ok(())
}

/// Mirrors `IRBuilder.h::CreateIsNull` -> `CreateICmpEQ` -> `Folder.FoldCmp`
/// (`IRBuilder.h::CreateICmp`) +
/// `ConstantFold.cpp::ConstantFoldCompareInstruction`: `icmp eq ptr null,
/// null` folds to `i1 true` under the default folder and no instruction is
/// inserted.
#[test]
fn constant_folder_folds_is_null_of_constant_null_without_instruction() -> Result<(), IrError> {
    let mut module = module_new!("folder-is-null")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type_no_parameters(bool_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let null =
        PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(ptr_ty.const_null().as_erased())?;

    let result = b.is_null(null, "isn")?;

    assert_eq!(
        Constant::try_from(b.resolve(result)?.as_erased())?,
        bool_ty.const_int(true).as_constant()
    );
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// Sibling of the `CreateIsNull` fold above for `IRBuilder.h::
/// CreateIsNotNull`: `icmp ne ptr null, null` folds to `i1 false` under the
/// default folder and no instruction is inserted.
#[test]
fn constant_folder_folds_is_not_null_of_constant_null_without_instruction() -> Result<(), IrError> {
    let mut module = module_new!("folder-is-not-null")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type_no_parameters(bool_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let null =
        PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(ptr_ty.const_null().as_erased())?;

    let result = b.is_not_null(null, "ok")?;

    assert_eq!(
        Constant::try_from(b.resolve(result)?.as_erased())?,
        bool_ty.const_int(false).as_constant()
    );
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// Mirrors `ConstantFold.cpp::evaluateICmpRelation`: a non-extern-weak
/// addrspace(0) global compared against null is known `ICMP_UGT`, so the
/// default folder resolves `icmp eq ptr @g, null` to `i1 false` (and `ne`
/// to `i1 true`) without materializing instructions.
#[test]
fn constant_folder_folds_pointer_cmp_global_vs_null_without_instruction() -> Result<(), IrError> {
    let mut module = module_new!("folder-ptr-cmp-global")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type(llvmkit_ir::AddressSpace::DEFAULT);
    let g = key.globals().add_global("g", i32_ty.const_zero())?;
    let gp = PointerValue::<llvmkit_ir::SpaceDyn, _, _>::try_from(
        m.resolve(g)?.as_global_constant_ptr().as_erased(),
    )?;
    let fn_ty = m.function_type_no_parameters(bool_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let eq = b.pointer_cmp(IntPredicate::Eq, gp, ptr_ty.const_null(), "eq")?;
    let ne = b.pointer_cmp(IntPredicate::Ne, gp, ptr_ty.const_null(), "ne")?;

    assert_eq!(
        Constant::try_from(b.resolve(eq)?.as_erased())?,
        bool_ty.const_int(false).as_constant()
    );
    assert_eq!(
        Constant::try_from(b.resolve(ne)?.as_erased())?,
        bool_ty.const_int(true).as_constant()
    );
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, InsertExtractElement)`
/// — a folded insertelement chain extracts the inserted
/// constants without materializing instructions.
#[test]
fn default_builder_folds_insert_extract_element_chain() -> Result<(), IrError> {
    let mut module = module_new!("folder-insert-extract-element")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let vec_ty = VectorType::of(i64_ty, lanes::<4>());
    let fn_ty = m.function_type_no_parameters(i64_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let elt1 = i64_ty.const_int(-1_i64);
    let elt2 = i64_ty.const_int(-2_i64);

    let vec = b.insert_element::<_, _, i8, _, _>(
        vec_ty.as_type().poison(),
        elt1,
        m.i8_type().const_int(1_i8),
        "v1",
    )?;
    let vec =
        b.insert_element::<_, _, i32, _, _>(vec, elt2, m.i32_type().const_int(2_i32), "v2")?;
    let x1 = b.extract_element::<_, i8, _, _>(vec, m.i8_type().const_int(1_i8), "x1")?;
    let x2 = b.extract_element::<_, i32, _, _>(vec, m.i32_type().const_int(2_i32), "x2")?;

    assert_eq!(Constant::try_from(b.resolve(x1)?)?, elt1.as_constant());
    assert_eq!(Constant::try_from(b.resolve(x2)?)?, elt2.as_constant());
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// llvmkit-specific subset of `llvm/include/llvm/IR/IRBuilder.h::CreateMul`:
/// custom folders receive `FoldNoWrapBinOp(Instruction::Mul, ...)` instead of
/// the plain binary hook.
#[test]
fn custom_folder_no_wrap_hook_receives_mul() -> Result<(), IrError> {
    let mut module = module_new!("folder-nowrap-hook-mul")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let folded = i32_ty.const_int(99_i32).as_erased();
    let b = IrBuilder::with_folder(
        &mut key,
        ReturningFolder {
            result: FolderReturn::NoWrapCall {
                opcode: BinaryOpcode::Mul,
                has_nuw: true,
                has_nsw: false,
                value: folded,
            },
        },
    )
    .position_at_end(entry)?;

    let result = b.int_mul_with_flags::<i32, _, _, _>(
        i32_ty.const_int(6_i32),
        i32_ty.const_int(7_i32),
        MulFlags::new().nuw(),
        "mul",
    )?;

    assert_eq!(b.resolve(result)?.as_erased(), folded);
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// llvmkit-specific subset of `llvm/include/llvm/IR/IRBuilder.h::CreateShl`:
/// custom folders receive `FoldNoWrapBinOp(Instruction::Shl, ...)` instead of
/// the plain binary hook.
#[test]
fn custom_folder_no_wrap_hook_receives_shl() -> Result<(), IrError> {
    let mut module = module_new!("folder-nowrap-hook-shl")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let folded = i32_ty.const_int(123_i32).as_erased();
    let b = IrBuilder::with_folder(
        &mut key,
        ReturningFolder {
            result: FolderReturn::NoWrapCall {
                opcode: BinaryOpcode::Shl,
                has_nuw: true,
                has_nsw: true,
                value: folded,
            },
        },
    )
    .position_at_end(entry)?;

    let result = b.int_shl_with_flags::<i32, _, _, _>(
        i32_ty.const_int(1_i32),
        i32_ty.const_int(3_i32),
        ShlFlags::new().nuw().nsw(),
        "shl",
    )?;

    assert_eq!(b.resolve(result)?.as_erased(), folded);
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, NoFolderNames)`:
/// `NoFolder` materializes the instruction and preserves the requested name.
#[test]
fn no_folder_names_add_instruction_exactly() -> Result<(), IrError> {
    let mut module = module_new!("nofolder-add")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let add = b.int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "add")?;

    let name = b.resolve(add)?.as_erased().name();
    assert_eq!(name.as_deref(), Some("add"));
    assert!(InstructionView::try_from(b.resolve(add)?.as_erased()).is_ok());
    assert_eq!(b.insert_block().instruction_count()?, 1);
    Ok(())
}

/// llvmkit-specific subset of `NoFolder.h`: with `NoFolder`, even all-constant
/// invalid `udiv` operands materialize a real instruction instead of poison.
#[test]
fn no_folder_emits_udiv_instruction_for_constants() -> Result<(), IrError> {
    let mut module = module_new!("nofolder-udiv")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let lhs = i32_ty.const_int(42_i32);
    let rhs = i32_ty.const_zero();

    let result = b.int_udiv::<i32, _, _, _>(lhs, rhs, "q")?;
    let instruction = InstructionView::try_from(b.resolve(result)?.as_erased())?;
    let Some(InstructionKind::Udiv(llvmkit_ir::ScalarOrVector::Scalar(udiv))) = instruction.kind()
    else {
        panic!("expected udiv instruction");
    };

    assert_eq!(udiv.lhs().as_erased(), lhs.as_erased());
    assert_eq!(udiv.rhs().as_erased(), rhs.as_erased());
    assert!(!udiv.is_exact());
    assert_eq!(b.resolve(result)?.as_erased().name().as_deref(), Some("q"));
    assert_eq!(b.insert_block().instruction_count()?, 1);
    Ok(())
}

/// llvmkit-specific subset of `IRBuilder.h::CreatePtrToAddr`: the builder
/// chooses the pointer address type from `DataLayout` and emits a distinct
/// `ptrtoaddr` cast, not `ptrtoint`.
#[test]
fn no_folder_emits_ptrtoaddr_instruction_with_address_type() -> Result<(), IrError> {
    let mut module = module_new!("nofolder-ptrtoaddr")?;
    let mut key = module.layout_token();
    let m = key.module();
    key.set_data_layout(DataLayout::parse("p1:64:64:64:32")?)?;
    let i32_ty = m.i32_type();
    let ptr1_ty = m.ptr_type_in::<1>();
    let fn_ty = m.function_type(i32_ty, [ptr1_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let ptr: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;

    let result = b.ptr_to_addr(ptr, "addr")?;
    let instruction = InstructionView::try_from(b.resolve(result)?.as_erased())?;
    // Match the exact cast opcode through the nested `CastKind`; the
    // `PtrToAddr` handle exposes a statically pointer-typed `src()`.
    let Some(InstructionKind::Cast(CastKind::PtrToAddr(cast))) = instruction.kind() else {
        panic!("expected ptrtoaddr cast instruction");
    };

    assert_eq!(cast.opcode(), CastOpcode::PtrToAddr);
    let src: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = cast.src();
    assert_eq!(src.as_erased(), ptr.as_erased());
    let typed_result: IntValueId<IntDyn, _> = result;
    assert_eq!(b.resolve(typed_result)?.ty().bit_width(), 32);
    assert_eq!(
        b.resolve(typed_result)?.as_erased().name().as_deref(),
        Some("addr")
    );
    assert_eq!(b.insert_block().instruction_count()?, 1);
    Ok(())
}

/// llvmkit-specific subset of `NoFolder.h`: with `NoFolder`, an all-constant
/// pointer compare still materializes a real `icmp` instruction.
#[test]
fn no_folder_emits_pointer_cmp_instruction_for_constant_nulls() -> Result<(), IrError> {
    let mut module = module_new!("nofolder-ptr-cmp")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type_no_parameters(bool_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let null = ptr_ty.const_null();

    let result = b.pointer_cmp(IntPredicate::Eq, null, null, "isn")?;
    let instruction = InstructionView::try_from(b.resolve(result)?.as_erased())?;
    let Some(InstructionKind::Icmp(IcmpKind::ScalarPointer(icmp))) = instruction.kind() else {
        panic!("expected icmp with scalar pointer operands");
    };

    assert_eq!(icmp.predicate(), IntPredicate::Eq);
    assert_eq!(icmp.lhs().as_erased(), null.as_erased());
    assert_eq!(icmp.rhs().as_erased(), null.as_erased());
    assert_eq!(
        b.resolve(result)?.as_erased().name().as_deref(),
        Some("isn")
    );
    assert_eq!(b.insert_block().instruction_count()?, 1);
    Ok(())
}

/// `Verifier::visitFCmpInst` and `Verifier::visitBinaryOperator` in
/// `llvm/lib/IR/Verifier.cpp` require the
/// operands to have the same exact type. A shared dynamic Rust marker
/// establishes only the floating-point category.
#[test]
fn dynamic_float_operations_check_exact_types_before_publication() -> IrResult<()> {
    use llvmkit_ir::{
        BuilderError, FastMathFlags, FloatDyn, FloatPredicate, FloatValue, OperandCheck,
    };

    let mut module = module_new!("float-operand-type")?;
    let mut key = module.layout_token();
    let m = key.module();
    let fn_ty = m.function_type(
        m.bool_type(),
        [m.f32_type().as_type(), m.f64_type().as_type()],
    )?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let f = m.resolve(f)?;
    let entry = f.append_basic_block(&mut key, "entry")?;
    let lhs: FloatValue<'_, FloatDyn, _> = f.param(0)?.try_into()?;
    let rhs: FloatValue<'_, FloatDyn, _> = f.param(1)?.try_into()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    for rejected in [
        b.fp_cmp(FloatPredicate::Oeq, lhs, rhs, ""),
        b.fp_cmp_fmf(FloatPredicate::Oeq, lhs, rhs, FastMathFlags::empty(), ""),
    ] {
        assert!(matches!(
            rejected,
            Err(IrError::Builder(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::FloatingPointCompare,
            })),
        ));
    }
    for rejected in [
        b.fp_add(lhs, rhs, ""),
        b.fp_add_fmf(lhs, rhs, FastMathFlags::empty(), ""),
    ] {
        assert!(matches!(
            rejected,
            Err(IrError::Builder(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::FloatingPointBinaryOperator,
            })),
        ));
    }
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolder.h`: the default folder folds
/// constants only; it does not invent InstSimplify-style `x + 0` for nonconstants.
#[test]
fn constant_folder_does_not_simplify_nonconstant_add_zero() -> Result<(), IrError> {
    let mut module = module_new!("folder-add-zero")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    let result = b.int_add(x, i32_ty.const_zero(), "sum")?;

    assert!(InstructionView::try_from(b.resolve(result)?.as_erased()).is_ok());
    assert_eq!(b.insert_block().instruction_count()?, 1);
    Ok(())
}

/// `llvmkit-specific subset` of `IRBuilderFolder.h`: custom folders may return
/// an existing value, but the builder rejects a value with the wrong type.
///
/// `ReturningFolder` overrides only the erased `fold_bin_op_dyn`, so
/// `int_add::<i32>` reaches it through the typed hook's *default* body
/// and the wrong-width result is caught by `folder::narrow_folded_int`'s
/// re-narrow. Both sides are integers, so that seam reports the two widths
/// rather than a `TypeMismatch { expected: Integer, got: Integer }` that could
/// not say which width was wrong (`Type::require_match`).
#[test]
fn custom_folder_wrong_type_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("folder-wrong-type")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let folded = i64_ty.const_int(0_i64).as_erased();
    let b = IrBuilder::with_folder(
        &mut key,
        ReturningFolder {
            result: FolderReturn::Value(folded),
        },
    )
    .position_at_end(entry)?;

    let err = b
        .int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "sum")
        .expect_err("wrong-type folded value is rejected");

    assert_eq!(err, IrError::OperandWidthMismatch { lhs: 32, rhs: 64 });
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// Typed-vs-dyn parity: `int_add::<i32>` (typed hook path,
/// `fold_int_bin_op`) and `int_add_dyn` (erased path, `fold_bin_op_dyn`)
/// must fold `add i32 7, 9` to the identical constant and printed module
/// under `ConstantFolder`. Closest upstream anchor: the constant-folding
/// rows of `unittests/IR/ConstantsTest.cpp` (`TEST(ConstantsTest, FoldFunctionCall)`
/// and neighboring `TEST(ConstantsTest, ...)` folds) that assert the folder
/// produces the same `ConstantInt` regardless of the call shape used to
/// reach it.
#[test]
fn typed_and_dyn_int_add_fold_to_identical_constant() -> Result<(), IrError> {
    let typed_text = {
        let mut module = module_new!("folder-typed-add")?;
        let mut key = module.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

        let result =
            b.int_add::<i32, _, _, _>(i32_ty.const_int(7_i32), i32_ty.const_int(9_i32), "sum")?;

        assert_eq!(
            Constant::try_from(b.resolve(result)?.as_erased())?,
            i32_ty.const_int(16_i32).as_constant()
        );
        assert_eq!(b.insert_block().instruction_count()?, 0);
        format!("{m}")
    };

    let dyn_text = {
        let mut module = module_new!("folder-typed-add")?;
        let mut key = module.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

        let result = b.int_add_dyn(
            i32_ty.const_int(7_i32).as_erased(),
            i32_ty.const_int(9_i32).as_erased(),
            "sum",
        )?;

        assert_eq!(
            Constant::try_from(b.resolve(result)?)?,
            i32_ty.const_int(16_i32).as_constant()
        );
        assert_eq!(b.insert_block().instruction_count()?, 0);
        format!("{m}")
    };

    assert_eq!(typed_text, dyn_text);
    Ok(())
}

/// A folder whose `fold_bin_op_dyn` override returns a wrong-width value for
/// `IntDyn` operands must yield `IrError::TypeMismatch` through the typed
/// `int_add::<IntDyn, _, _, _>` path. This locks the
/// `narrow_folded_int` default-delegation seam: `WideningDynFolder` overrides
/// only the erased `fold_bin_op_dyn` hook, so `int_add`'s call to
/// `fold_int_bin_op` runs the trait's *default* body (`folder.rs`'s
/// `fold_int_bin_op<W>` -- there is no native override here), which forwards
/// to `fold_bin_op_dyn` and then re-narrows the erased result by `TypeSlot`
/// through `narrow_folded_int`. That re-narrow call is where the wrong-width
/// 64-bit replacement is rejected; the builder's own `accept_folded_int`
/// type check (`ir_builder.rs`) is never reached on this path, because
/// `fold_int_bin_op` already returns `Err(TypeMismatch)` before
/// `int_add` gets to call it.
///
/// `accept_folded_int` is only reachable behind a
/// *native* override of a typed hook (`fold_int_bin_op<W>` or one of its
/// siblings) that itself returns `Some(IntValue<'ctx, W, B>)` without going
/// through `narrow_folded_int` -- which `WideningDynFolder`, overriding only
/// the erased hook, deliberately is not.
///
/// Such an override *can* now be written from an external crate -- and is,
/// immediately below: [`NarrowingTypedFolder`] is that override, and
/// [`external_narrow_override_wrong_width_rejected_by_accept_folded_int`]
/// drives it to the acceptor. This paragraph is therefore executable rather
/// than aspirational; the file failing to compile would falsify it. Slice
/// 1.1's `IntWidth::narrow` is a safe, public construction of
/// `IntValue<'ctx, W, B>` from an erased `Value`, generic over arbitrary `W`
/// (`tests/generic_narrowing.rs` exercises it from this same external-test
/// position), so `Ok(Some(W::narrow(v)?))` typechecks inside a generic
/// `fold_int_bin_op<W>` override. That does not let an external folder forge
/// a width -- `narrow` checks the payload's real type against `W` -- but at
/// `W = IntDyn` the marker proves only "some integer", so such a folder
/// *can* reach `accept_folded_int` with a payload whose width contradicts
/// the operands'. Nothing breaks, and that reachability is exactly why
/// Slice 1.2 made `accept_folded_int` check *unconditionally* instead of
/// only for the erased markers: the acceptor re-checks the fold result's
/// runtime type against the operand's for every marker, so the wrong-width
/// payload is rejected there. The unconditional acceptor is what makes the
/// now-writable override safe.
///
/// What stays closed is forging a *static* `W` from outside: every
/// `TryFrom<Value>` / `IntoIntValue` impl is per concrete marker, and the
/// crate-internal `IntValue::from_value_unchecked` escape hatch -- the one
/// unchecked mint, which `ConstantFolder`'s typed hooks no longer use (all
/// nine route through `W::narrow` / `K::narrow` as of Slice 1.1) -- is
/// `pub(crate)`, unreachable from this external test crate. Confirmed by
/// the sibling compile-fail golden
/// `tests/compile_fail/folder_typed_wrong_width.rs`, which locks exactly
/// this shape (`Ok(Some(concrete_width_value))` inside a generic
/// `fold_int_bin_op<W>` override) as a compiler error
/// (`E0308: mismatched types`), and independently reproduced with a
/// `TryFrom`-based construction attempt (same wall, different error:
/// `IntValue<'ctx, W, B>: TryFrom<Value<'ctx, B>>` is not implemented for
/// generic `W`, and adding it as an extra `where` bound on the impl is
/// itself rejected -- an impl may not add bounds beyond what the trait
/// declares for a generic method). `IntWidth::narrow` does not breach that
/// wall: it is the same per-marker `TryFrom`, reached through a method the
/// `IntWidth` bound already carries, so the checked narrow rides in on a
/// bound the trait declares rather than one the impl adds -- what is new is
/// the bound, not the capability.
///
/// The wrong-width replacement value is built once in the test (where the
/// owning `Module` is available to mint a 64-bit `IntDyn` constant) and
/// carried inside the folder, so the trait-required `fold_bin_op_dyn`
/// override -- generic over any `Value<'ctx, B>` operand -- can answer with
/// it unconditionally.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
struct WideningDynFolder<'ctx, B: llvmkit_ir::ModuleBrand> {
    replacement: Value<'ctx, B>,
}

impl<'ctx, B: llvmkit_ir::ModuleBrand + 'ctx> IrBuilderFolder<'ctx, B>
    for WideningDynFolder<'ctx, B>
{
    fn fold_bin_op_dyn(
        &self,
        _: llvmkit_ir::FoldWriter<'_, B>,
        _opcode: BinaryOpcode,
        _lhs: Value<'ctx, B>,
        _rhs: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        // Deliberately answers with a 64-bit constant zero regardless of the
        // (32-bit) operand width -- these ARE the erased hooks (they have no
        // default body to bypass), so overriding only them routes the typed
        // `int_add::<IntDyn, ...>` call through the matching *typed* hook's
        // default body, which re-narrows this erased result via
        // `narrow_folded_int`'s TypeSlot check. That is the seam this test
        // exercises -- not the builder's separate `accept_folded_int` type
        // check, which only runs behind a typed hook's *native* override
        // (see the struct doc comment above for why no such override is
        // reachable from this external crate).
        Ok(Some(self.replacement))
    }

    // `IRBuilder::CreateAdd` reaches `FoldNoWrapBinOp` and `CreateUDiv`
    // reaches `FoldExactBinOp`, so an erased folder that means to answer
    // *any* integer emitter has to answer through all three. Which one a
    // given emitter picks is the dispatch's subject, not this folder's.
    fn fold_no_wrap_bin_op_dyn(
        &self,
        writer: llvmkit_ir::FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        _flags: OverflowFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        self.fold_bin_op_dyn(writer, opcode, lhs, rhs)
    }

    fn fold_exact_bin_op_dyn(
        &self,
        writer: llvmkit_ir::FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        _exact: ExactFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        self.fold_bin_op_dyn(writer, opcode, lhs, rhs)
    }
}

/// `llvm/include/llvm/IR/IRBuilderFolder.h` `Value*` folder hook contract:
/// locks the `IntValue<IntDyn>` builder-side `TypeSlot` re-check the
/// typed-folder rewrite (task 5) preserves for erased markers -- an erased
/// `fold_bin_op_dyn` override that answers with a wrong-width replacement
/// must still be caught by `narrow_folded_int`'s runtime check rather than
/// silently accepted.
///
/// Also the guard on `narrow_folded_int`'s *shape*: this is the case that
/// makes it irreplaceable by `W::narrow`. Here `W = IntDyn`, and
/// `IntDyn::narrow` accepts ANY integer width (the marker names none), so
/// rewriting the seam to narrow-to-the-marker would delete exactly this
/// check and let the 64-bit replacement through for 32-bit operands.
/// `narrow_folded_int` compares against `lhs`'s *runtime* type instead --
/// see `Type::require_match`.
#[test]
fn dyn_marker_fold_keeps_runtime_width_check() -> Result<(), IrError> {
    let mut module = module_new!("folder-dyn-widen")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_dyn_ty = m.custom_width_int_type(32)?;
    let i64_dyn_ty = m.custom_width_int_type(64)?;
    let fn_ty = m.function_type_no_parameters(m.i32_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let folder = WideningDynFolder {
        replacement: i64_dyn_ty.const_zero().as_erased(),
    };
    let b = IrBuilder::with_folder(&mut key, folder).position_at_end(entry)?;

    let lhs = i32_dyn_ty.const_int_checked(1_i32)?;
    let rhs = i32_dyn_ty.const_int_checked(2_i32)?;

    let err = b
        .int_add::<IntDyn, _, _, _>(lhs, rhs, "sum")
        .expect_err("64-bit fold result for 32-bit IntDyn operands is rejected");

    assert_eq!(err, IrError::OperandWidthMismatch { lhs: 32, rhs: 64 });
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}

/// The executable proof of the reachability claim in [`WideningDynFolder`]'s
/// doc above: a folder that reaches the builder's `accept_folded_int` from
/// *outside* the crate, through a **native** `fold_int_bin_op<W>` override
/// whose body constructs its `IntValue<'ctx, W, B>` return with Slice 1.1's
/// public [`IntWidth::narrow`].
///
/// **This file compiling at all is the proof.** This is an integration test:
/// it lives outside `llvmkit-ir` and therefore has exactly a downstream
/// user's visibility. `IntValue::from_value_unchecked` -- the unchecked mint
/// the in-crate `HostileTypedFolder` (`src/ir_builder.rs::tests`) uses to
/// reach the same acceptor -- is `pub(crate)` and simply does not exist from
/// here, so no such shortcut is available and none is used. `W::narrow` is a
/// safe, checked, public construction callable behind the bare `W: IntWidth`
/// bound the trait method already declares, which is what makes
/// `Ok(Some(W::narrow(v)?))` typecheck where the equivalent `TryFrom` would
/// demand a `where` clause the trait's signature forbids adding.
///
/// Narrowing is *not* a width forgery, and the two markers show the split:
///
/// - At a **static** `W` (`i32`, `Width<7>`, ...) `narrow` checks the
///   payload's real IR type against `W` and this folder's 64-bit
///   `replacement` is rejected inside the override itself -- the builder is
///   never even asked to accept it. The static marker is self-guaranteeing
///   *on this route* precisely because `narrow` is checked.
/// - At `W = `[`IntDyn`] the marker names no width, so `narrow` proves only
///   "some integer" and *succeeds* on the 64-bit payload. The override then
///   hands `int_add` an `IntValue<'ctx, IntDyn, B>` whose runtime
///   width contradicts the 32-bit operands', and the builder's
///   `accept_folded_int` is the only thing left between that payload and the
///   IR.
///
/// That second bullet is why Slice 1.2 made `accept_folded_int` check
/// **unconditionally** rather than only for erased markers: the acceptor
/// compares the fold result's runtime type against the operand's for every
/// marker, so it catches what `narrow` structurally cannot at a dyn marker.
/// [`external_narrow_override_wrong_width_rejected_by_accept_folded_int`]
/// drives exactly that case.
///
/// Contrast [`WideningDynFolder`] above, which overrides only the *erased*
/// hooks and is therefore caught one seam earlier, by `narrow_folded_int`
/// inside the matching typed hook's default body. A native override replaces
/// that default body outright, so `narrow_folded_int` never runs here.
///
/// What stays closed is forging a *static* `W`: the sibling compile-fail
/// golden `tests/compile_fail/folder_typed_wrong_width.rs` locks
/// `Ok(Some(concrete_width_value))` inside a generic `fold_int_bin_op<W>`
/// override as `E0308: mismatched types`. `narrow` does not breach that
/// wall -- it returns the caller's `W`, never a concrete one.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
struct NarrowingTypedFolder<'ctx, B: llvmkit_ir::ModuleBrand> {
    /// An erased 64-bit constant, deliberately the wrong width for the
    /// 32-bit operands the test folds. Erased (`Value`, not
    /// `IntValue<'ctx, i64, B>`) because `narrow`'s input is an erased
    /// `Value` -- that erasure is the whole point: this is the shape a real
    /// external folder would hold after computing a replacement dynamically.
    replacement: Value<'ctx, B>,
}

impl<'ctx, B: llvmkit_ir::ModuleBrand + 'ctx> IrBuilderFolder<'ctx, B>
    for NarrowingTypedFolder<'ctx, B>
{
    fn fold_int_bin_op<W: IntWidth>(
        &self,
        _: llvmkit_ir::FoldWriter<'_, B>,
        _opcode: BinaryOpcode,
        _lhs: IntValue<'ctx, W, B>,
        _rhs: IntValue<'ctx, W, B>,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        // The line the `WideningDynFolder` doc claims an external crate can
        // now write, written from an external crate. No `unsafe`, no
        // `pub(crate)` escape hatch, no extra `where` bound on the impl --
        // just the `W: IntWidth` bound the trait method itself declares.
        //
        // At `W = IntDyn` this narrow SUCCEEDS on a 64-bit payload (the
        // marker names no width to contradict), so a wrong-width
        // `IntValue<'ctx, IntDyn, B>` flows out of this native override and
        // straight into `accept_folded_int` -- `narrow_folded_int` is part
        // of the default body this override replaced and never runs.
        Ok(Some(W::narrow(self.replacement)?))
    }

    // As `WideningDynFolder`: the emitter picks its hook by opcode, so a
    // folder meaning to answer `int_add` has to override the hook
    // `IRBuilder::CreateAdd` reaches.
    fn fold_int_bin_op_no_wrap<W: IntWidth>(
        &self,
        writer: llvmkit_ir::FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
        _flags: OverflowFlags,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        self.fold_int_bin_op(writer, opcode, lhs, rhs)
    }

    fn fold_int_bin_op_exact<W: IntWidth>(
        &self,
        writer: llvmkit_ir::FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
        _exact: ExactFlags,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        self.fold_int_bin_op(writer, opcode, lhs, rhs)
    }
}

/// `llvm/include/llvm/IR/IRBuilderFolder.h` typed fold hook contract, from
/// the external-folder position: locks `accept_folded_int`
/// (`src/ir_builder.rs`) as the seam that rejects a wrong-width result from
/// an **external** native `fold_int_bin_op<W>` override built with the
/// public [`IntWidth::narrow`] -- the route Slice 1.1 opened and the
/// in-crate `from_value_unchecked` siblings in
/// `src/ir_builder.rs::tests::hostile_native_typed_override_*` cannot reach
/// from a downstream user's visibility.
///
/// Trace confirming *this* line rejects, not `narrow_folded_int`:
/// `int_add::<IntDyn, _, _, _>` routes through `int_binop_flagged`, whose
/// `Add` arm calls `self.folder.fold_int_bin_op_no_wrap(self.fold_writer(), BinaryOpcode::Add,
/// lhs, rhs, OverflowFlags::new())` -- the hook `IRBuilder::CreateAdd`
/// reaches. [`NarrowingTypedFolder`]'s override of it is *native*, so it
/// runs directly and
/// the trait's default body -- the only caller of `fold_bin_op_dyn` and
/// `narrow_folded_int` -- is bypassed entirely. Inside the override,
/// `IntDyn::narrow(replacement)` succeeds: the payload is an integer, and
/// `IntDyn` asserts nothing about width. The resulting
/// `IntValue<'ctx, IntDyn, B>` (real IR type: 64-bit) returns to
/// `int_add`, which forwards it to `self.accept_folded_int(folded, lhs)`.
/// There, `folded.as_erased().ty().id() != like.as_erased().ty().id()` is
/// `true` -- 64-bit payload against `lhs`'s 32-bit custom-width type -- so
/// the acceptor returns `Err(IrError::OperandWidthMismatch { lhs: 32, rhs: 64 })`
/// and no instruction is inserted.
///
/// This is the case that makes the acceptor's unconditionality load-bearing
/// for *external* code, not just for in-crate folder bugs: `narrow` is a
/// checked construction, but at a dyn marker there is nothing for it to
/// check the width against. Deleting the acceptor's check -- or re-keying it
/// on the folder's own claim about `W`, as the pre-`bf57e17` shape did --
/// would let this 64-bit payload reach the IR as a 32-bit add's result.
#[test]
fn external_narrow_override_wrong_width_rejected_by_accept_folded_int() -> Result<(), IrError> {
    let mut module = module_new!("external-narrow-folder")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_dyn_ty = m.custom_width_int_type(32)?;
    let i64_dyn_ty = m.custom_width_int_type(64)?;
    let fn_ty = m.function_type_no_parameters(m.i32_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

    let folder = NarrowingTypedFolder {
        replacement: i64_dyn_ty.const_zero().as_erased(),
    };
    let b = IrBuilder::with_folder(&mut key, folder).position_at_end(entry)?;

    let lhs = i32_dyn_ty.const_int_checked(1_i32)?;
    let rhs = i32_dyn_ty.const_int_checked(2_i32)?;

    let err = b
        .int_add::<IntDyn, _, _, _>(lhs, rhs, "sum")
        .expect_err("64-bit narrow-built fold result for 32-bit IntDyn operands is rejected");

    assert_eq!(err, IrError::OperandWidthMismatch { lhs: 32, rhs: 64 });
    assert_eq!(b.insert_block().instruction_count()?, 0);
    Ok(())
}
