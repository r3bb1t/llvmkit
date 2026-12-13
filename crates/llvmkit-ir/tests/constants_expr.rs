//! Constant-expression, blockaddress, and token-none tests.

use llvmkit_ir::{
    ApInt, ArrayType, CastOpcode, Constant, ConstantError, ConstantExprError, ConstantExprFlags,
    ConstantExprInRange, ConstantExprOpcode, ConstantFolder, Dyn, DynBrand, ElemDyn,
    GepConstantError, GepNoWrapFlags, IntoConstantValue, IrBuilder, IrBuilderFolder, IrError,
    LenDyn, Linkage, Module, ModuleBrand, OverflowingConstantExprFlags, PtrAuthRequirement, Type,
    Value, VectorType, lanes, module_new,
};

fn module_text<B: ModuleBrand, S>(m: &Module<B, S>) -> String {
    format!("{m}")
}

/// `Constant::getNullValue` of `ty`, a vector of `element`: llvmkit has no one
/// call for it.
fn null_vector<'m, E>(
    writer: llvmkit_ir::ConstantWriter<'_, 'm, DynBrand>,
    ty: VectorType<'m, ElemDyn, LenDyn, DynBrand>,
    element: E,
) -> Constant<'m, DynBrand>
where
    E: IntoConstantValue<'m, DynBrand> + Copy,
{
    let count = usize::try_from(ty.min_len().get()).expect("the count fits");
    ty.const_vector(writer, core::iter::repeat_n(element, count))
        .expect("the elements have the vector's element type")
        .as_constant()
}

/// `ConstantExpr::getPointerCast`, which `ConstantFolder::CreatePointerCast`
/// forwards to.
fn pointer_cast<'m>(
    writer: llvmkit_ir::FoldWriter<'_, DynBrand>,
    value: Constant<'m, DynBrand>,
    ty: Type<'m, DynBrand>,
) -> Value<'m, DynBrand> {
    ConstantFolder
        .create_pointer_cast(writer, value, ty)
        .expect("a valid pointer cast")
        .expect("a constant folds")
}

/// `ConstantExpr::getIntToPtr` and `getAddrSpaceCast`, through
/// `ConstantFolder::FoldCast`.
fn cast<'m>(
    writer: llvmkit_ir::FoldWriter<'_, DynBrand>,
    opcode: CastOpcode,
    value: Value<'m, DynBrand>,
    ty: Type<'m, DynBrand>,
) -> Value<'m, DynBrand> {
    ConstantFolder
        .fold_cast_dyn(writer, opcode, value, ty)
        .expect("a valid cast")
        .expect("a constant folds")
}

/// Port of `unittests/IR/ConstantsTest.cpp::TEST(ConstantsTest, PointerCast)`.
#[test]
fn upstream_pointer_cast() {
    let mut module = Module::dynamic("C").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let int64_ty = m.i64_type();
    let ptr_vec_ty = m.vector_type(ptr_ty, lanes::<4>()).expect("a pointer");
    let int64_vec_ty = m.vector_type(int64_ty, lanes::<4>()).expect("an integer");
    let ptr_scalable_vec_ty = m
        .scalable_vector_type(ptr_ty, lanes::<4>())
        .expect("a pointer");
    let int64_scalable_vec_ty = m
        .scalable_vector_type(int64_ty, lanes::<4>())
        .expect("an integer");

    let null_ptr = ptr_ty.const_null().as_constant();
    let null_int64 = int64_ty.const_zero();

    let null_ptr_vec = null_vector(key.constants(), ptr_vec_ty, null_ptr);
    let null_ptr_scalable_vec = null_vector(key.constants(), ptr_scalable_vec_ty, null_ptr);
    let null_int64_vec = null_vector(key.constants(), int64_vec_ty, null_int64);
    let null_int64_scalable_vec = null_vector(key.constants(), int64_scalable_vec_ty, null_int64);
    // ptrtoint ptr to i64
    assert_eq!(
        null_int64.as_erased(),
        pointer_cast(key.fold_writer(), null_ptr, int64_ty.as_type())
    );

    // bitcast ptr to ptr
    assert_eq!(
        null_ptr.as_erased(),
        pointer_cast(key.fold_writer(), null_ptr, ptr_ty.as_type())
    );

    // ptrtoint <4 x ptr> to <4 x i64>
    assert_eq!(
        null_int64_vec.as_erased(),
        pointer_cast(key.fold_writer(), null_ptr_vec, int64_vec_ty.as_type())
    );

    // ptrtoint <vscale x 4 x ptr> to <vscale x 4 x i64>
    assert_eq!(
        null_int64_scalable_vec.as_erased(),
        pointer_cast(
            key.fold_writer(),
            null_ptr_scalable_vec,
            int64_scalable_vec_ty.as_type()
        )
    );

    // bitcast <4 x ptr> to <4 x ptr>
    assert_eq!(
        null_ptr_vec.as_erased(),
        pointer_cast(key.fold_writer(), null_ptr_vec, ptr_vec_ty.as_type())
    );

    // bitcast <vscale x 4 x ptr> to <vscale x 4 x ptr>
    assert_eq!(
        null_ptr_scalable_vec.as_erased(),
        pointer_cast(
            key.fold_writer(),
            null_ptr_scalable_vec,
            ptr_scalable_vec_ty.as_type()
        )
    );

    let ptr1_ty = m.ptr_type_in::<1>();
    let k = int64_ty.const_int(1234_i64).as_erased();

    let ptr_from_k = cast(key.fold_writer(), CastOpcode::IntToPtr, k, ptr_ty.as_type());
    let ptr1_from_k = cast(
        key.fold_writer(),
        CastOpcode::IntToPtr,
        k,
        ptr1_ty.as_type(),
    );
    // Make sure that addrspacecast of inttoptr is not folded away.
    assert_ne!(
        k,
        cast(
            key.fold_writer(),
            CastOpcode::AddrSpaceCast,
            ptr_from_k,
            ptr1_ty.as_type()
        )
    );
    assert_ne!(
        k,
        cast(
            key.fold_writer(),
            CastOpcode::AddrSpaceCast,
            ptr1_from_k,
            ptr_ty.as_type()
        )
    );

    let null_ptr0 = ptr_ty.const_null().as_erased();
    let null_ptr1 = ptr1_ty.const_null().as_erased();

    // Make sure that addrspacecast of null is not folded away.
    assert_ne!(
        null_ptr0,
        cast(
            key.fold_writer(),
            CastOpcode::AddrSpaceCast,
            null_ptr0,
            ptr1_ty.as_type()
        )
    );

    assert_ne!(
        null_ptr1,
        cast(
            key.fold_writer(),
            CastOpcode::AddrSpaceCast,
            null_ptr1,
            ptr_ty.as_type()
        )
    );
}

fn assert_line(text: &str, expected: &str) {
    for line in text.lines() {
        if line == expected {
            return;
        }
    }
    panic!("missing line `{expected}` in:\n{text}");
}

/// `ConstantExpr::getBitCast` asserts `CastInst::castIsValid(BitCast, C, Ty)`,
/// and the constant-expression builder asks the same predicate, so a bitcast
/// between scalable vectors of unequal size is refused (`<vscale x 2 x i64>`
/// is 128 x vscale bits, `<vscale x 2 x i32>` 64) and one between equal sizes
/// (`<vscale x 4 x i16>`) builds.
///
/// llvmkit-specific regression (D10, D11): the builder's hand-written copy gave
/// a scalable vector no bit width and compared the two missing widths as
/// equal, so it accepted the first. No upstream fixture builds a scalable
/// constant-expression cast; the search is named on
/// `parser_types.rs::a_constexpr_cast_between_fixed_and_scalable_vectors_is_rejected`.
#[test]
fn a_constant_bitcast_asks_cast_is_valid() -> Result<(), IrError> {
    let mut module = module_new!("constexpr-scalable-bitcast")?;
    let mut key = module.layout_token();
    let m = key.module();
    let wide = VectorType::scalable_of(m.i64_type(), lanes::<2>()).as_type();
    let narrow = VectorType::scalable_of(m.i32_type(), lanes::<2>()).as_type();
    let halves = VectorType::scalable_of(m.i16_type(), lanes::<4>()).as_type();
    let refused = key.constants().constant_expr(
        narrow,
        ConstantExprOpcode::BitCast,
        [wide.poison().as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    );
    assert!(
        matches!(
            refused,
            Err(IrError::Constant(ConstantError::Expression(
                ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::BitCast
                }
            )))
        ),
        "{refused:?}"
    );
    key.constants().constant_expr(
        narrow,
        ConstantExprOpcode::BitCast,
        [halves.poison().as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    Ok(())
}

/// Port of `ConstantFold.cpp::ConstantFoldCastInstruction`: null operands fold
/// to the destination null value before PPC double-double bitcast target checks
/// can force the expression to remain unfolded.
#[test]
fn constant_expr_bitcast_round_trips() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_bitcast")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i128_ty = m.i128_type();
    let bits = i128_ty.const_int(0_i128);
    let ppc_ty = m.ppc_fp128_type();
    let bitcast = key.constants().constant_expr(
        ppc_ty.as_type(),
        ConstantExprOpcode::BitCast,
        [bits.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    key.globals().add_global("p", bitcast)?;
    let text = module_text(m);
    assert_line(
        &text,
        "@p = global ppc_fp128 0xM00000000000000000000000000000000",
    );
    m.verify_borrowed()?;
    Ok(())
}

/// `llvmkit-specific subset`: `test/Assembler/ptrtoaddr.ll` covers the
/// upstream `ptrtoaddr` spelling; this test asserts the single addrspace(0)
/// printed form exposed by llvmkit's API.
#[test]
fn constant_expr_ptrtoaddr_round_trips() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_ptrtoaddr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    let g = key.globals().add_global("g", zero)?;
    let expr = key.constants().constant_expr(
        m.i64_type().as_type(),
        ConstantExprOpcode::PtrToAddr,
        [m.resolve(g)?.as_global_constant_ptr().as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    key.globals().add_global("addr", expr)?;

    let text = module_text(m);
    assert_line(&text, "@addr = global i64 ptrtoaddr (ptr @g to i64)");
    Ok(())
}

/// `llvmkit-specific subset`: `test/Assembler/pr119818.ll` and
/// `uselistorder_bb.ll` exercise blockaddress constants; this test asserts the
/// single printed `blockaddress(@f, %entry)` form exposed by llvmkit's API.
#[test]
fn blockaddress_constant_round_trips() -> Result<(), IrError> {
    let mut module = module_new!("blockaddress_const")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let addr = key.constants().block_address(m.resolve(f)?, &entry)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let terminator = b.ret_void()?.1;
    assert!(terminator.is_terminator());
    key.globals().add_global("addr", addr)?;

    let text = module_text(m);
    assert_line(&text, "@addr = global ptr blockaddress(@f, %entry)");
    m.verify_borrowed()?;
    Ok(())
}

/// Mirrors `BlockAddress::get(Function*, BasicBlock*)`: the blockaddress
/// constant has the function pointer type, including function address space.
#[test]
fn blockaddress_constant_uses_function_address_space() -> Result<(), IrError> {
    let mut module = module_new!("blockaddress_addrspace_const")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .function_builder::<(), _>("f", fn_ty)
        .linkage(Linkage::External)
        .address_space(llvmkit_ir::address_space::<2>())
        .build()?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let addr = key.constants().block_address(m.resolve(f)?, &entry)?;
    let b = IrBuilder::new_for::<()>(&mut key).position_at_end(entry)?;
    let terminator = b.ret_void()?.1;
    assert!(terminator.is_terminator());
    key.globals().add_global("addr", addr)?;

    let text = module_text(m);
    assert_line(
        &text,
        "@addr = global ptr addrspace(2) blockaddress(@f, %entry)",
    );
    m.verify_borrowed()?;
    Ok(())
}

/// Mirrors `llvm/lib/AsmParser/LLParser.cpp::parseValID` `kw_none` and
/// `llvm/lib/IR/AsmWriter.cpp::writeConstantInternal`: token constants print
/// as `none`.
#[test]
fn token_none_round_trips() -> Result<(), IrError> {
    let m = module_new!("token_none")?;
    let none = m.token_none();
    let text = format!("{}", none.as_erased());
    assert_eq!(text, "token none");
    Ok(())
}

/// Mirrors LLVM 22 `LLParser::parseValID`: the constructible
/// `ConstantExprOpcode` surface is exactly the accepted parser branch set.
#[test]
fn constant_expr_opcode_surface_matches_llvm22_parse_val_id() {
    fn keyword(opcode: ConstantExprOpcode) -> &'static str {
        match opcode {
            ConstantExprOpcode::Add => "add",
            ConstantExprOpcode::Sub => "sub",
            ConstantExprOpcode::Xor => "xor",
            ConstantExprOpcode::GetElementPtr => "getelementptr",
            ConstantExprOpcode::ShuffleVector => "shufflevector",
            ConstantExprOpcode::InsertElement => "insertelement",
            ConstantExprOpcode::ExtractElement => "extractelement",
            ConstantExprOpcode::Trunc => "trunc",
            ConstantExprOpcode::PtrToAddr => "ptrtoaddr",
            ConstantExprOpcode::PtrToInt => "ptrtoint",
            ConstantExprOpcode::IntToPtr => "inttoptr",
            ConstantExprOpcode::BitCast => "bitcast",
            ConstantExprOpcode::AddrSpaceCast => "addrspacecast",
        }
    }
    let keywords = [
        ConstantExprOpcode::Add,
        ConstantExprOpcode::Sub,
        ConstantExprOpcode::Xor,
        ConstantExprOpcode::GetElementPtr,
        ConstantExprOpcode::ShuffleVector,
        ConstantExprOpcode::InsertElement,
        ConstantExprOpcode::ExtractElement,
        ConstantExprOpcode::Trunc,
        ConstantExprOpcode::PtrToAddr,
        ConstantExprOpcode::PtrToInt,
        ConstantExprOpcode::IntToPtr,
        ConstantExprOpcode::BitCast,
        ConstantExprOpcode::AddrSpaceCast,
    ]
    .map(keyword);
    assert_eq!(
        keywords.as_slice(),
        [
            "add",
            "sub",
            "xor",
            "getelementptr",
            "shufflevector",
            "insertelement",
            "extractelement",
            "trunc",
            "ptrtoaddr",
            "ptrtoint",
            "inttoptr",
            "bitcast",
            "addrspacecast",
        ]
    );
}

/// Port of `Instructions.cpp::CastInst::castIsValid`: scalar pointers may
/// bitcast to and from one-lane fixed pointer vectors in the same address
/// space.
#[test]
fn bitcast_scalar_pointer_and_one_lane_pointer_vector_round_trip() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_ptr_vec_bitcast")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let vec_ptr_ty = VectorType::of(ptr_ty, lanes::<1>());
    let g = key.globals().add_global("g", i32_ty.const_zero())?;
    let scalar = m.resolve(g)?.as_global_constant_ptr();
    let to_vec = key.constants().constant_expr(
        vec_ptr_ty.as_type(),
        ConstantExprOpcode::BitCast,
        [scalar.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let vector =
        vec_ptr_ty.const_vector::<llvmkit_ir::Constant<'_, _>, _>(key.constants(), [scalar])?;
    let to_scalar = key.constants().constant_expr(
        ptr_ty.as_type(),
        ConstantExprOpcode::BitCast,
        [vector.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    key.globals().add_global("to_vec", to_vec)?;
    key.globals().add_global("to_scalar", to_scalar)?;
    let text = module_text(m);
    assert_line(
        &text,
        "@to_vec = global <1 x ptr> bitcast (ptr @g to <1 x ptr>)",
    );
    assert_line(
        &text,
        "@to_scalar = global ptr bitcast (<1 x ptr> <ptr @g> to ptr)",
    );
    Ok(())
}

/// `llvmkit-specific subset` of `Verifier.cpp::Verifier::visitConstantExpr`:
/// pointer bitcasts may only bitcast to pointer types with matching address
/// spaces, but llvmkit reports its own exact diagnostic text.
#[test]
fn invalid_bitcast_constant_expr_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_invalid_bitcast")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    let g = key.globals().add_global("g", zero)?;
    let ptr = m.resolve(g)?.as_global_constant_ptr().as_erased();

    let err = key
        .constants()
        .constant_expr(
            m.i64_type().as_type(),
            ConstantExprOpcode::BitCast,
            [ptr],
            [],
            [],
            ConstantExprFlags::none(),
        )
        .expect_err("pointer-to-integer bitcast constexpr is rejected");
    assert_eq!(
        err,
        IrError::Constant(ConstantError::Expression(
            ConstantExprError::InvalidOperands {
                opcode: ConstantExprOpcode::BitCast
            }
        ))
    );

    key.constants().constant_expr(
        m.ptr_type_in::<0>().as_type(),
        ConstantExprOpcode::BitCast,
        [ptr],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    Ok(())
}

/// `llvmkit-specific subset` of `Verifier.cpp::Verifier::visitConstantExpr`:
/// getelementptr constant expressions validate aggregate index walks, but
/// llvmkit reports its own exact diagnostic text.
#[test]
fn invalid_gep_constant_expr_indices_are_rejected() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_invalid_gep")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let struct_ty = m.struct_type([i32_ty.as_type()])?;
    let init = struct_ty.const_struct(key.constants(), [i32_ty.const_zero().as_constant()])?;
    let g = key.globals().add_global("g", init)?;
    let zero = i32_ty.const_zero();
    let one = i32_ty.const_int(1i32);

    let err = key
        .constants()
        .constant_expr_with_options(
            m.ptr_type_in::<0>().as_type(),
            ConstantExprOpcode::GetElementPtr,
            [
                m.resolve(g)?.as_global_constant_ptr().as_erased(),
                zero.as_erased(),
                one.as_erased(),
            ],
            [],
            [],
            llvmkit_ir::ConstantExprOptions::new().source_ty(struct_ty.as_type()),
        )
        .expect_err("out-of-range struct GEP index is rejected");
    assert_eq!(err, IrError::from(GepConstantError::InvalidIndices));
    Ok(())
}

/// Ports `ShuffleVectorInst::isValidOperands`: constant-expression mask
/// vectors are valid only when their element type is i32.
#[test]
fn invalid_shufflevector_constant_expr_non_i32_mask_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_bad_shuffle_mask")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let vec_i32_ty = VectorType::of(i32_ty, lanes::<2>());
    let vec_i64_ty = VectorType::of(i64_ty, lanes::<2>());
    let one = i32_ty.const_int(1i32);
    let two = i32_ty.const_int(2i32);
    let three = i32_ty.const_int(3i32);
    let four = i32_ty.const_int(4i32);
    let lhs = vec_i32_ty
        .const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(key.constants(), [one, two])?;
    let rhs = vec_i32_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [three, four],
    )?;
    let zero64 = i64_ty.const_zero();
    let one64 = i64_ty.const_int(1i64);
    let mask = vec_i64_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i64, _>, _>(
        key.constants(),
        [zero64, one64],
    )?;

    let err = key
        .constants()
        .constant_expr(
            vec_i32_ty.as_type(),
            ConstantExprOpcode::ShuffleVector,
            [lhs.as_erased(), rhs.as_erased(), mask.as_erased()],
            [],
            [],
            ConstantExprFlags::none(),
        )
        .expect_err("i64 shufflevector mask is rejected");
    assert_eq!(
        err,
        IrError::from(ConstantExprError::InvalidOperands {
            opcode: ConstantExprOpcode::ShuffleVector
        })
    );
    Ok(())
}

/// Ports `ShuffleVectorInst::isValidOperands`: fixed-vector mask elements
/// must be smaller than `2 * V1Size`.
#[test]
fn invalid_shufflevector_constant_expr_out_of_range_mask_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_bad_shuffle_mask_range")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let vec_i32_ty = VectorType::of(i32_ty, lanes::<2>());
    let one = i32_ty.const_int(1i32);
    let two = i32_ty.const_int(2i32);
    let three = i32_ty.const_int(3i32);
    let four = i32_ty.const_int(4i32);
    let lhs = vec_i32_ty
        .const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(key.constants(), [one, two])?;
    let rhs = vec_i32_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [three, four],
    )?;
    let zero = i32_ty.const_zero();
    let out_of_range = i32_ty.const_int(4i32);
    let mask = vec_i32_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [zero, out_of_range],
    )?;

    let err = key
        .constants()
        .constant_expr(
            vec_i32_ty.as_type(),
            ConstantExprOpcode::ShuffleVector,
            [lhs.as_erased(), rhs.as_erased(), mask.as_erased()],
            [],
            [],
            ConstantExprFlags::none(),
        )
        .expect_err("out-of-range shufflevector mask is rejected");
    assert_eq!(
        err,
        IrError::from(ConstantExprError::InvalidOperands {
            opcode: ConstantExprOpcode::ShuffleVector
        })
    );
    Ok(())
}

/// Mirrors `llvm/lib/IR/ConstantFold.cpp::ConstantFoldShuffleVectorInstruction`:
/// constant-expression `shufflevector` folds using the vector mask operand.
#[test]
fn shufflevector_constant_expr_uses_mask_operand_when_folding() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_shuffle_fold")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let src_ty = VectorType::of(i32_ty, lanes::<2>());
    let result_ty = VectorType::of(i32_ty, lanes::<3>());
    let one = i32_ty.const_int(1_i32);
    let two = i32_ty.const_int(2_i32);
    let three = i32_ty.const_int(3_i32);
    let four = i32_ty.const_int(4_i32);
    let lhs = src_ty
        .const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(key.constants(), [one, two])?;
    let rhs = src_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [three, four],
    )?;
    let zero = i32_ty.const_zero();
    let rhs_lane_one = i32_ty.const_int(3_i32);
    let lhs_lane_one = i32_ty.const_int(1_i32);
    let mask = result_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [zero, rhs_lane_one, lhs_lane_one],
    )?;

    let folded = key.constants().constant_expr(
        result_ty.as_type(),
        ConstantExprOpcode::ShuffleVector,
        [lhs.as_erased(), rhs.as_erased(), mask.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    key.globals().add_global("shuf", folded)?;
    let text = module_text(m);
    assert_line(&text, "@shuf = global <3 x i32> <i32 1, i32 4, i32 2>");
    Ok(())
}

/// Ports `ShuffleVectorInst::isValidOperands` / `getShuffleMask`: top-level
/// poison and scalable undef masks are undef-equivalent mask constants, and
/// constant-expression shuffles fold all-poison masks to poison results.
#[test]
fn shufflevector_constant_expr_poison_and_scalable_undef_masks_fold() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_shuffle_poison_masks")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fixed_ty = VectorType::of(i32_ty, lanes::<2>());
    let one = i32_ty.const_int(1_i32);
    let two = i32_ty.const_int(2_i32);
    let lhs = fixed_ty
        .const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(key.constants(), [one, two])?;
    let rhs = fixed_ty
        .const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(key.constants(), [one, two])?;
    let fixed_mask = fixed_ty.as_type().poison().as_constant();
    let folded = key.constants().constant_expr(
        fixed_ty.as_type(),
        ConstantExprOpcode::ShuffleVector,
        [lhs.as_erased(), rhs.as_erased(), fixed_mask.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    assert_eq!(folded, fixed_ty.as_type().poison().as_constant());

    let scalable_ty = VectorType::scalable_of(i32_ty, lanes::<2>());
    let lhs = scalable_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [i32_ty.const_int(1_i32), i32_ty.const_int(1_i32)],
    )?;
    let rhs = scalable_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [i32_ty.const_int(2_i32), i32_ty.const_int(2_i32)],
    )?;
    let scalable_mask = scalable_ty.as_type().undef().as_constant();
    let folded = key.constants().constant_expr(
        scalable_ty.as_type(),
        ConstantExprOpcode::ShuffleVector,
        [lhs.as_erased(), rhs.as_erased(), scalable_mask.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    assert_eq!(folded, scalable_ty.as_type().poison().as_constant());
    Ok(())
}

/// llvmkit-specific verifier guard for `Constants.cpp::ConstantExpr::getShuffleVector`:
/// the parser-style third mask operand is the only shufflevector mask payload,
/// so direct API callers cannot append a fourth raw mask list.
#[test]
fn shufflevector_constant_expr_rejects_extra_raw_mask_payload() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_shuffle_extra_mask")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let vec_ty = VectorType::of(i32_ty, lanes::<2>());
    let lhs = vec_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [i32_ty.const_int(1_i32), i32_ty.const_int(2_i32)],
    )?;
    let rhs = vec_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [i32_ty.const_int(3_i32), i32_ty.const_int(4_i32)],
    )?;
    let mask = vec_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [i32_ty.const_zero(), i32_ty.const_int(1_i32)],
    )?;

    let err = key
        .constants()
        .constant_expr(
            vec_ty.as_type(),
            ConstantExprOpcode::ShuffleVector,
            [lhs.as_erased(), rhs.as_erased(), mask.as_erased()],
            [],
            [0_i32],
            ConstantExprFlags::none(),
        )
        .expect_err("raw mask payload is rejected for parser-style shufflevector");
    assert_eq!(
        err,
        IrError::from(ConstantExprError::InvalidOperands {
            opcode: ConstantExprOpcode::ShuffleVector
        })
    );
    Ok(())
}

/// Ports `ShuffleVectorInst::isValidOperands`: scalable vector masks accept
/// undef and aggregate-zero constants; llvmkit's aggregate-zero representation
/// prints as `zeroinitializer`.
///
/// The two shuffled operands were `<i32 1, i32 2>` and `<i32 3, i32 4>` — a
/// shape LLVM has no constructor for, since `ConstantVector::get` takes a fixed
/// count. `VectorType::const_vector` now requires a scalable constant's lanes
/// to agree, so both are splats; the mask, which is what the test is about,
/// is unchanged.
#[test]
fn scalable_shufflevector_zero_mask_is_accepted() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_scalable_shuffle_zero_mask")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let vec_i32_ty = VectorType::scalable_of(i32_ty, lanes::<2>());
    let lhs = vec_i32_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [i32_ty.const_int(1i32), i32_ty.const_int(1i32)],
    )?;
    let rhs = vec_i32_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [i32_ty.const_int(3i32), i32_ty.const_int(3i32)],
    )?;
    let zero = i32_ty.const_zero();
    let mask = vec_i32_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [zero, zero],
    )?;

    let expr = key.constants().constant_expr(
        vec_i32_ty.as_type(),
        ConstantExprOpcode::ShuffleVector,
        [lhs.as_erased(), rhs.as_erased(), mask.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let text = format!("{}", expr.as_erased());
    assert!(text.contains("zeroinitializer"), "{text}");
    Ok(())
}

/// Ports `ConstantExpr::isSupportedGetElementPtr` and recursive
/// `Type::isScalableTy`: aggregate source types containing scalable vectors
/// are invalid constant-GEP base elements.
#[test]
fn invalid_gep_constant_expr_scalable_aggregate_source_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_scalable_gep_source")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let scalable = VectorType::scalable_of(i8_ty, lanes::<1>());
    let source_ty = ArrayType::of(scalable, 2);
    let ptr = m.ptr_type_in::<0>().const_null();
    let one = m.i64_type().const_int(1i64);

    let err = key
        .constants()
        .constant_expr_with_options(
            m.ptr_type_in::<0>().as_type(),
            ConstantExprOpcode::GetElementPtr,
            [ptr.as_erased(), one.as_erased()],
            [],
            [],
            llvmkit_ir::ConstantExprOptions::new().source_ty(source_ty.as_type()),
        )
        .expect_err("scalable aggregate GEP source is rejected");
    assert_eq!(err, IrError::from(GepConstantError::ScalableSourceElement));
    Ok(())
}

/// Ports `Constants.cpp::ConstantExprKeyType`: empty subclass flag payloads do
/// not create distinct constant-expression arena entries.
#[test]
fn empty_constant_expr_flags_are_canonicalized_before_interning() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_empty_flags")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let lhs = i32_ty.const_int(1i32);
    let rhs = i32_ty.const_int(2i32);

    let plain = key.constants().constant_expr(
        i32_ty.as_type(),
        ConstantExprOpcode::Add,
        [lhs.as_erased(), rhs.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let empty_flags = key.constants().constant_expr(
        i32_ty.as_type(),
        ConstantExprOpcode::Add,
        [lhs.as_erased(), rhs.as_erased()],
        [],
        [],
        ConstantExprFlags::Overflowing(OverflowingConstantExprFlags::none()),
    )?;

    assert_eq!(plain, empty_flags);
    Ok(())
}
/// Ports `Constants.cpp::ConstantExpr::getGetElementPtr`: once the required
/// GEP result is vector-typed, scalar sequential indices are splatted before
/// the `ConstantExprKeyType` lookup.
#[test]
fn vector_gep_scalar_sequential_indices_are_splatted_before_interning() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_vector_gep_splat")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let source_ty = ArrayType::of(i8_ty, 4);
    let ptr = m.ptr_type_in::<0>().const_null();
    let zero = i64_ty.const_zero();
    let one = i64_ty.const_int(1i64);
    let vec_i64_ty = VectorType::of(i64_ty, lanes::<2>());
    let vector_index = vec_i64_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i64, _>, _>(
        key.constants(),
        [zero, one],
    )?;
    let result_ty = VectorType::of(m.ptr_type_in::<0>(), lanes::<2>());

    let gep = key.constants().constant_expr_with_options(
        result_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [ptr.as_erased(), vector_index.as_erased(), zero.as_erased()],
        [],
        [],
        llvmkit_ir::ConstantExprOptions::new().source_ty(source_ty.as_type()),
    )?;
    key.globals().add_global("slot", gep)?;

    let text = format!("{m}");
    assert!(
        text.contains("@slot = global <2 x ptr> getelementptr ([4 x i8], ptr null, <2 x i64> <i64 0, i64 1>, <2 x i64> zeroinitializer)"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `Constants.cpp::ConstantExpr::getGetElementPtr`: vector index element
/// counts are checked against the requested GEP result before struct-index
/// splats are scalarized.
#[test]
fn vector_gep_struct_index_width_mismatch_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_vector_gep_struct_index_width")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let source_ty = m.struct_type([i8_ty.as_type()])?;
    let ptr_ty = m.ptr_type_in::<0>();
    let result_ty = VectorType::of(ptr_ty, lanes::<4>());
    let base = result_ty.const_vector(key.constants(), [ptr_ty.const_null(); 4])?;
    let zero64 = i64_ty.const_zero();
    let zero32 = i32_ty.const_zero();
    let wrong_index_ty = VectorType::of(i32_ty, lanes::<2>());
    let wrong_struct_index = wrong_index_ty
        .const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
            key.constants(),
            [zero32, zero32],
        )?;

    let err = key
        .constants()
        .constant_expr_with_options(
            result_ty.as_type(),
            ConstantExprOpcode::GetElementPtr,
            [
                base.as_erased(),
                zero64.as_erased(),
                wrong_struct_index.as_erased(),
            ],
            [],
            [],
            llvmkit_ir::ConstantExprOptions::new().source_ty(source_ty.as_type()),
        )
        .expect_err("mismatched vector struct index width is rejected before scalarization");
    assert_eq!(err, IrError::from(GepConstantError::VectorWidthMismatch));
    Ok(())
}

/// llvmkit-specific subset of `LLParser::parseValID`/`ConstantsContext.h`:
/// public `ConstantExprInRange` construction canonicalizes APInt words outside
/// the declared bit width before interning.
///
/// Since `ConstantExprInRange` began holding two `ApInt`s rather than raw
/// words, this is `ApInt`'s own canonicalization doing the work — a 64-bit
/// `ApInt::from_words` keeps one word and drops the rest — but the property the
/// interner depends on is the same and is still worth pinning here: two ranges
/// spelled differently for the same value must intern to one constant.
#[test]
fn constant_expr_gep_inrange_words_are_truncated_before_interning() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_inrange_canonical_words")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let g = key.globals().add_global("g", i8_ty.const_zero())?;
    let ptr = m.resolve(g)?.as_global_constant_ptr();
    let offset = m.i64_type().const_int(1i64);
    let canonical_range =
        ConstantExprInRange::new(ApInt::from_words(64, &[0]), ApInt::from_words(64, &[1]));
    let high_word_range = ConstantExprInRange::new(
        ApInt::from_words(64, &[0, u64::MAX]),
        ApInt::from_words(64, &[1, u64::MAX]),
    );

    let canonical = key.constants().constant_expr_with_options(
        m.ptr_type_in::<0>().as_type(),
        ConstantExprOpcode::GetElementPtr,
        [ptr.as_erased(), offset.as_erased()],
        [],
        [],
        llvmkit_ir::ConstantExprOptions::new()
            .source_ty(i8_ty.as_type())
            .flags(ConstantExprFlags::gep_with_in_range(
                GepNoWrapFlags::empty(),
                canonical_range,
            )),
    )?;
    let high_word = key.constants().constant_expr_with_options(
        m.ptr_type_in::<0>().as_type(),
        ConstantExprOpcode::GetElementPtr,
        [ptr.as_erased(), offset.as_erased()],
        [],
        [],
        llvmkit_ir::ConstantExprOptions::new()
            .source_ty(i8_ty.as_type())
            .flags(ConstantExprFlags::gep_with_in_range(
                GepNoWrapFlags::empty(),
                high_word_range,
            )),
    )?;

    assert_eq!(canonical, high_word);
    Ok(())
}

/// llvmkit-specific subset of `LLParser::parseValID` constant-GEP `inrange`
/// handling: the parser truncates/extents endpoints to the base pointer's
/// index width before constructing the range, so the public constructor rejects
/// non-canonical widths.
#[test]
fn constant_expr_gep_inrange_width_must_match_base_index_width() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_inrange_width")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let g = key.globals().add_global("g", i8_ty.const_zero())?;
    let offset = m.i64_type().const_int(1i64);
    let wrong_width_range =
        ConstantExprInRange::new(ApInt::from_words(32, &[0]), ApInt::from_words(32, &[1]));

    let err = key
        .constants()
        .constant_expr_with_options(
            m.ptr_type_in::<0>().as_type(),
            ConstantExprOpcode::GetElementPtr,
            [
                m.resolve(g)?.as_global_constant_ptr().as_erased(),
                offset.as_erased(),
            ],
            [],
            [],
            llvmkit_ir::ConstantExprOptions::new()
                .source_ty(i8_ty.as_type())
                .flags(ConstantExprFlags::gep_with_in_range(
                    GepNoWrapFlags::empty(),
                    wrong_width_range,
                )),
        )
        .expect_err("public GEP inrange width must be canonical");
    assert_eq!(err, IrError::from(GepConstantError::InRangeBitWidth));
    Ok(())
}

/// Ports `GetElementPtrInst::getGEPReturnType` plus
/// `LLParser::convertValIDToValue`: a vector GEP result preserves the base
/// pointer address space, and a mismatched annotated result type is rejected.
#[test]
fn invalid_gep_constant_expr_address_space_mismatch_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("constexpr_invalid_gep_addrspace")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let target = key
        .globals()
        .global_builder("g", i8_ty.as_type())
        .address_space(llvmkit_ir::address_space::<1>())
        .initializer(i8_ty.const_zero())
        .build()?;
    let i64_ty = m.i64_type();
    let vec_i64_ty = VectorType::of(i64_ty, lanes::<2>());
    let zero = i64_ty.const_zero();
    let one = i64_ty.const_int(1i64);
    let vector_index = vec_i64_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i64, _>, _>(
        key.constants(),
        [zero, one],
    )?;
    let wrong_result_ty = VectorType::of(m.ptr_type_in::<0>(), lanes::<2>());

    let err = key
        .constants()
        .constant_expr_with_options(
            wrong_result_ty.as_type(),
            ConstantExprOpcode::GetElementPtr,
            [
                m.resolve(target)?.as_global_constant_ptr().as_erased(),
                vector_index.as_erased(),
            ],
            [],
            [],
            llvmkit_ir::ConstantExprOptions::new().source_ty(i8_ty.as_type()),
        )
        .expect_err("GEP result address space must match the base pointer");
    assert_eq!(err, IrError::from(GepConstantError::AddressSpaceMismatch));
    Ok(())
}

/// Ports `Constants.cpp::ConstantPtrAuth::get`: the C++ signature requires
/// pointer-shaped operands, and llvmkit reports the equivalent runtime
/// diagnostic for its generic Rust input API. Writer elision removes only
/// trailing defaults.
#[test]
fn ptrauth_constructor_requires_five_operand_shape() -> Result<(), IrError> {
    let mut module = module_new!("ptrauth_constructor")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let g = key.globals().add_global("g", i8_ty.const_zero())?;
    let ptr = m.resolve(g)?.as_global_constant_ptr();
    let auth_key = m.i32_type().const_zero();
    let disc = m.i64_type().const_int(1i64);
    let addr_disc = m.ptr_type_in::<0>().const_null();
    let signed = key
        .constants()
        .ptr_auth(ptr, auth_key, disc, addr_disc, ptr)?;
    key.globals().add_global("signed", signed)?;

    let text = module_text(m);
    assert_line(
        &text,
        "@signed = global ptr ptrauth (ptr @g, i32 0, i64 1, ptr null, ptr @g)",
    );

    // Resolving the pointer rebuilds the constant under the same writer.
    let forward = key.constants().forward_ref_value_placeholder(ptr.ty())?;
    let pending =
        key.constants()
            .ptr_auth(forward.as_constant(), auth_key, disc, addr_disc, ptr)?;
    key.globals().add_global("pending", pending)?;
    assert!(matches!(
        m.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    forward.replace_all_uses_with(&mut key, ptr.as_erased())?;
    assert_line(
        &module_text(m),
        "@pending = global ptr ptrauth (ptr @g, i32 0, i64 1, ptr null, ptr @g)",
    );

    let bad = key
        .constants()
        .ptr_auth(ptr, auth_key, disc, addr_disc, auth_key);
    assert_eq!(
        bad,
        Err(IrError::from(PtrAuthRequirement::DeactivationSymbolType))
    );

    let constant_expr_pointer = key.constants().constant_expr_with_options(
        m.ptr_type_in::<0>().as_type(),
        ConstantExprOpcode::GetElementPtr,
        [addr_disc.as_erased(), disc.as_erased()],
        [],
        [],
        llvmkit_ir::ConstantExprOptions::new().source_ty(i8_ty.as_type()),
    )?;
    let bad_deactivation =
        key.constants()
            .ptr_auth(ptr, auth_key, disc, addr_disc, constant_expr_pointer);
    assert_eq!(
        bad_deactivation,
        Err(IrError::from(PtrAuthRequirement::DeactivationSymbolValue))
    );

    let defaulted = key.constants().ptr_auth(
        ptr,
        auth_key,
        m.i64_type().const_zero(),
        addr_disc,
        addr_disc,
    )?;
    key.globals().add_global("defaulted", defaulted)?;
    let text = module_text(m);
    assert_line(&text, "@defaulted = global ptr ptrauth (ptr @g, i32 0)");
    Ok(())
}
