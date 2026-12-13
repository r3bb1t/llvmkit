//! Ports the `Intrinsic::getOrInsertDeclaration(M, ID, RetTy, ArgTys)` and
//! `IRBuilder::CreateIntrinsic(RetTy, ID, Args)` tests of
//! `unittests/IR/IntrinsicsTest.cpp`, in upstream's order.
//!
//! The fixture's `SetUp` is [`Fixture::set_up`]. `Constant::getNullValue` of a
//! vector is [`Fixture::null_vector`], because llvmkit has no one call for it.
//! `CI->getCalledFunction()` is looked up by the callee's name. A `Function` as
//! an operand is `as_global_constant_ptr`, because a `FunctionValue`'s own type
//! is its signature, and that constant's is the `ptr` `GlobalValue::getType`
//! answers.

use llvmkit_ir::{
    Constant, ConstantFolder, Dyn, DynBrand, ElemDyn, FunctionValue, IntoConstantValue,
    IntrinsicId, IntrinsicInst, IrBuilder, IrError, LayoutToken, LenDyn, Linkage, Module,
    PositionedAtEnd, Type, VectorType, lanes,
};

fn intrinsic(name: &str) -> IntrinsicId {
    IntrinsicId::lookup(name).expect("a known intrinsic")
}

/// `Function *F = ...; F->getIntrinsicID(), ...` as one assertion, in the order
/// every declaration test checks them.
fn assert_declaration(
    function: FunctionValue<'_, Dyn, DynBrand>,
    id: IntrinsicId,
    return_type: Type<'_, DynBrand>,
    arg_size: u32,
    is_var_arg: bool,
    name: &str,
) {
    assert_eq!(function.intrinsic_id(), Some(id));
    assert_eq!(function.return_type(), return_type);
    assert_eq!(function.arg_count(), arg_size);
    assert_eq!(function.signature().is_var_arg(), is_var_arg);
    assert_eq!(function.name().as_deref(), Some(name));
}

/// `CI->getIntrinsicID()`, `CI->getType()`, `CI->arg_size()` and
/// `CI->getCalledFunction()->isVarArg()`, in that order.
fn assert_call(
    m: &Module<DynBrand>,
    call: IntrinsicInst<'_, Dyn, DynBrand>,
    id: IntrinsicId,
    return_type: Type<'_, DynBrand>,
    arg_size: usize,
    is_var_arg: bool,
) {
    let call = call.call();
    let callee = call.callee().name().expect("an intrinsic has a name");
    let called = m
        .resolve(m.function_dyn(&callee).expect("the callee is declared"))
        .expect("live ID");
    assert_eq!(called.intrinsic_id(), Some(id));
    assert_eq!(call.to_erased().ty(), return_type);
    assert_eq!(call.args().count(), arg_size);
    assert_eq!(called.signature().is_var_arg(), is_var_arg);
}

/// `class IntrinsicsTest`'s fixture.
struct Fixture {
    m: Module<DynBrand>,
}

impl Fixture {
    /// `M = std::make_unique<Module>("Test", Context)` and the `void @test()`
    /// its `BB` lives in.
    fn set_up() -> Self {
        let mut m_owner = Module::dynamic("Test").expect("create test module");
        let mut m_layout = m_owner.layout_token();
        let m = m_layout.module();
        let signature = m
            .function_type_no_parameters(m.void_type())
            .expect("a valid signature");
        m_layout
            .globals()
            .add_function_dyn("test", signature, Linkage::External)
            .expect("a fresh name");
        Self { m: m_owner }
    }

    /// `IRBuilder<> Builder(BB)`, over the layout token of the fixture's
    /// module (`f.m.layout_token()`).
    fn builder<'k, 'm>(
        key: &'k mut LayoutToken<'m, DynBrand>,
    ) -> IrBuilder<'k, 'm, DynBrand, ConstantFolder, PositionedAtEnd, Dyn> {
        let m = key.module();
        let test = m.function_dyn("test").expect("declared in `set_up`");
        let block = m
            .resolve(test)
            .expect("live ID")
            .append_basic_block(key, "")
            .expect("append block");
        IrBuilder::new_for::<Dyn>(key)
            .try_position_at_end(block)
            .expect("the block is the builder's module's")
    }

    /// `Constant::getNullValue` of `ty`, a vector of `element`.
    fn null_vector<'m, E>(
        m_layout: &mut LayoutToken<'m, DynBrand>,
        ty: VectorType<'m, ElemDyn, LenDyn, DynBrand>,
        element: E,
    ) -> Constant<'m, DynBrand>
    where
        E: IntoConstantValue<'m, DynBrand> + Copy,
    {
        let count = usize::try_from(ty.min_len().get()).expect("the count fits");
        ty.const_vector(m_layout.constants(), core::iter::repeat_n(element, count))
            .expect("the elements have the vector's element type")
            .as_constant()
    }
}

/// Port of `TEST_F(IntrinsicsTest, NonOverloadedIntrinsic)`.
#[test]
fn upstream_non_overloaded_intrinsic() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let ret_ty = m.void_type().as_type();
    let arg_tys = [m.i1_type().as_type()];

    let id = intrinsic("llvm.assume");
    let declared = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_signature(id, ret_ty, arg_tys)
        .expect("the signature fits");

    assert_declaration(
        m.resolve(declared).expect("live ID"),
        id,
        ret_ty,
        1,
        false,
        "llvm.assume",
    );
}

/// Port of `TEST_F(IntrinsicsTest, OverloadedIntrinsicScalar)`.
#[test]
fn upstream_overloaded_intrinsic_scalar() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let ret_ty = m.i32_type().as_type();
    let arg_tys = [m.i32_type().as_type(), m.i32_type().as_type()];

    let id = intrinsic("llvm.umax");
    let declared = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_signature(id, ret_ty, arg_tys)
        .expect("the signature fits");

    assert_declaration(
        m.resolve(declared).expect("live ID"),
        id,
        ret_ty,
        2,
        false,
        "llvm.umax.i32",
    );
}

/// Port of `TEST_F(IntrinsicsTest, OverloadedIntrinsicVector)`.
#[test]
fn upstream_overloaded_intrinsic_vector() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let ret_ty = m
        .vector_type(m.i32_type(), lanes::<4>())
        .expect("a valid element")
        .as_type();
    let arg_tys = [ret_ty, ret_ty];

    let id = intrinsic("llvm.umax");
    let declared = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_signature(id, ret_ty, arg_tys)
        .expect("the signature fits");

    assert_declaration(
        m.resolve(declared).expect("live ID"),
        id,
        ret_ty,
        2,
        false,
        "llvm.umax.v4i32",
    );
}

/// Port of `TEST_F(IntrinsicsTest, OverloadedIntrinsicAddressSpace)`.
#[test]
fn upstream_overloaded_intrinsic_address_space() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let ret_ty = m.void_type().as_type();
    let arg_tys = [
        m.ptr_type_in::<1>().as_type(), // ptr addrspace(1)
        m.i32_type().as_type(),         // rw
        m.i32_type().as_type(),         // locality
        m.i32_type().as_type(),         // cache type
    ];

    let id = intrinsic("llvm.prefetch");
    let declared = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_signature(id, ret_ty, arg_tys)
        .expect("the signature fits");

    assert_declaration(
        m.resolve(declared).expect("live ID"),
        id,
        ret_ty,
        4,
        false,
        "llvm.prefetch.p1",
    );
}

/// Port of `TEST_F(IntrinsicsTest, VarArgIntrinsicStatepoint)`.
#[test]
fn upstream_var_arg_intrinsic_statepoint() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let ret_ty = m.token_type().as_type();
    let arg_tys = [
        m.i64_type().as_type(),         // ID
        m.i32_type().as_type(),         // NumPatchBytes
        m.ptr_type_in::<0>().as_type(), // Target
        m.i32_type().as_type(),         // NumCallArgs
        m.i32_type().as_type(),         // Flags
    ];

    let id = intrinsic("llvm.experimental.gc.statepoint");
    let declared = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_signature(id, ret_ty, arg_tys)
        .expect("the signature fits");

    assert_declaration(
        m.resolve(declared).expect("live ID"),
        id,
        ret_ty,
        5,
        true,
        "llvm.experimental.gc.statepoint.p0",
    );
}

/// Port of `TEST_F(IntrinsicsTest, DifferentOverloads)`.
#[test]
fn upstream_different_overloads() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let id = intrinsic("llvm.umax");

    // i32 version
    let ret_ty32 = m.i32_type().as_type();
    let func32 = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_signature(id, ret_ty32, [ret_ty32, ret_ty32])
        .expect("the signature fits");

    // i64 version
    let ret_ty64 = m.i64_type().as_type();
    let func64 = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_signature(id, ret_ty64, [ret_ty64, ret_ty64])
        .expect("the signature fits");

    assert_ne!(
        func32, func64,
        "Different overloads should be different functions"
    );
    assert_eq!(
        m.resolve(func32).expect("live ID").name().as_deref(),
        Some("llvm.umax.i32")
    );
    assert_eq!(
        m.resolve(func64).expect("live ID").name().as_deref(),
        Some("llvm.umax.i64")
    );
}

/// Port of `TEST_F(IntrinsicsTest, IRBuilderCreateIntrinsicScalar)`.
#[test]
fn upstream_ir_builder_create_intrinsic_scalar() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let mut builder = Fixture::builder(&mut key);

    let ret_ty = m.i32_type().as_type();
    let args = [
        m.i32_type().const_int(10_i32).as_erased(),
        m.i32_type().const_int(20_i32).as_erased(),
    ];

    let id = intrinsic("llvm.umax");
    let call = builder
        .intrinsic_call_by_signature(ret_ty, id, args, "")
        .expect("the signature fits");

    assert_call(m, m.resolve(call).expect("live ID"), id, ret_ty, 2, false);
}

/// Port of `TEST_F(IntrinsicsTest, IRBuilderCreateIntrinsicVector)`.
#[test]
fn upstream_ir_builder_create_intrinsic_vector() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let ret_ty = m
        .vector_type(m.i32_type(), lanes::<4>())
        .expect("a valid element");
    let null = Fixture::null_vector(&mut key, ret_ty, m.i32_type().const_zero());
    let args = [null.as_erased(), null.as_erased()];

    let mut builder = Fixture::builder(&mut key);

    let id = intrinsic("llvm.umax");
    let call = builder
        .intrinsic_call_by_signature(ret_ty.as_type(), id, args, "")
        .expect("the signature fits");

    assert_call(
        m,
        m.resolve(call).expect("live ID"),
        id,
        ret_ty.as_type(),
        2,
        false,
    );
}

/// Port of `TEST_F(IntrinsicsTest, IRBuilderCreateIntrinsicAddressSpace)`.
#[test]
fn upstream_ir_builder_create_intrinsic_address_space() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let mut builder = Fixture::builder(&mut key);

    let ret_ty = m.void_type().as_type();
    let args = [
        m.ptr_type_in::<1>().const_null().as_erased(), // ptr addrspace(1) null
        m.i32_type().const_int(0_i32).as_erased(),     // rw
        m.i32_type().const_int(3_i32).as_erased(),     // locality
        m.i32_type().const_int(1_i32).as_erased(),     // cache type
    ];

    let id = intrinsic("llvm.prefetch");
    let call = builder
        .intrinsic_call_by_signature(ret_ty, id, args, "")
        .expect("the signature fits");

    assert_call(m, m.resolve(call).expect("live ID"), id, ret_ty, 4, false);
    assert!(m.function_dyn("llvm.prefetch.p1").is_some());
}

/// Port of `TEST_F(IntrinsicsTest, IRBuilderCreateIntrinsicVarArg)`.
#[test]
fn upstream_ir_builder_create_intrinsic_var_arg() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();

    // Create a dummy function to call through statepoint
    let dummy_fn_ty = m
        .function_type_no_parameters(m.void_type())
        .expect("a valid signature");
    let dummy_fn = key
        .globals()
        .add_function_dyn("dummy", dummy_fn_ty, Linkage::External)
        .expect("a fresh name");

    let ret_ty = m.token_type().as_type();
    let mut builder = Fixture::builder(&mut key);
    let args = [
        m.i64_type().const_int(0_i64).as_erased(), // ID
        m.i32_type().const_int(0_i32).as_erased(), // NumPatchBytes
        m.resolve(dummy_fn)
            .expect("live ID")
            .as_global_constant_ptr()
            .as_erased(), // Target
        m.i32_type().const_int(0_i32).as_erased(), // NumCallArgs
        m.i32_type().const_int(0_i32).as_erased(), // Flags
    ];

    let id = intrinsic("llvm.experimental.gc.statepoint");
    let call = builder
        .intrinsic_call_by_signature(ret_ty, id, args, "")
        .expect("the signature fits");

    assert_call(m, m.resolve(call).expect("live ID"), id, ret_ty, 5, true);
}

/// A signature no overload of the intrinsic fits is refused, where
/// `Intrinsic::getOrInsertDeclaration` asserts `MatchIntrinsicTypes_Match`.
/// llvmkit-specific (D10): upstream's assert has no test, since `TEST_F`s here
/// pass only fitting signatures.
#[test]
fn a_signature_no_overload_fits_is_refused() {
    let mut f = Fixture::set_up();
    let mut key = f.m.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type().as_type();
    let i64_ty = m.i64_type().as_type();

    let id = intrinsic("llvm.umax");
    let refused = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_signature(id, i32_ty, [i32_ty, i64_ty]);
    assert!(refused.is_err(), "{refused:?}");
    assert!(m.function_dyn("llvm.umax.i32").is_none());
}

/// **No upstream counterpart**: upstream's `MatchIntrinsicTypes_NoMatchArg` names
/// no intrinsic, so the error is llvmkit's. Pins that both of
/// `matchIntrinsicType`'s refusals of a parameter name the intrinsic asked about:
/// `if (Infos.empty()) return true`, "If we ran out of descriptors, there are too
/// many arguments", and `case IITDescriptor::VarArg: return true`. The signature
/// each table does accept is the positive control.
#[test]
fn a_parameter_past_the_table_is_refused_by_the_intrinsics_name() {
    let mut f = Fixture::set_up();
    let mut type_layout = f.m.layout_token();
    let m = type_layout.module();
    let i1_ty = m.bool_type().as_type();
    let i32_ty = m.i32_type().as_type();
    let i64_ty = m.i64_type().as_type();
    let void_ty = m.void_type();
    let mismatch = |name: &str| {
        Some(IrError::IntrinsicSignatureMismatch {
            name: name.to_owned(),
        })
    };

    let abs = intrinsic("llvm.abs");
    let extra_parameter = m
        .function_type(i32_ty, [i32_ty, i1_ty, i32_ty])
        .expect("a valid function type");
    assert_eq!(
        abs.match_signature(m.into(), extra_parameter).err(),
        mismatch("llvm.abs")
    );
    let fits = m
        .function_type(i32_ty, [i32_ty, i1_ty])
        .expect("a valid function type");
    assert!(abs.match_signature(m.into(), fits).is_ok());

    let stackmap = intrinsic("llvm.experimental.stackmap");
    let parameter_for_the_vararg = m
        .function_type(void_ty, [i64_ty, i32_ty, i32_ty])
        .expect("a valid function type");
    assert_eq!(
        stackmap
            .match_signature(m.into(), parameter_for_the_vararg)
            .err(),
        mismatch("llvm.experimental.stackmap")
    );
    let fits = type_layout
        .types()
        .typed_varargs_function_type::<(), (i64, i32)>()
        .expect("a valid function type");
    assert!(stackmap.match_signature(m.into(), fits).is_ok());
}
