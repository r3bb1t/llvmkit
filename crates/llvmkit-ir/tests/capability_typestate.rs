//! Capability-typed handles (D1, D8): a module's verification state decides the
//! capability of the handles it mints.
//!
//! llvmkit-specific: LLVM has no verification typestate and no capability on a
//! `Value *`, so nothing upstream can be ported here.

use core::any::TypeId;
use llvmkit_ir::{
    AddFlags, AtomicCmpXchgConfig, AtomicCmpXchgInstId, AtomicRmwBinOp, AtomicRmwConfig,
    AtomicRmwInstId, AtomicRmwOrdering, BlockId, CallInstId, Callee, CapabilityOf,
    CmpXchgFailureOrdering, CmpXchgSuccessOrdering, Dyn, DynBrand, FloatDyn, FpPhiInstId,
    FreezeInstId, FunctionId, FunctionValue, InstructionKind, InstructionView, IntDyn, IntValue,
    IntrinsicDescriptor, IntrinsicId, IntrinsicInstId, IrBuilder, IrError, Linkage, Module,
    ModuleState, Mutable, NoFolder, OperandRole, OtherPhiInstId, OverflowingBinaryOperator,
    PhiInstId, PhiKind, PointerPhiInstId, PointerValue, PossiblyExactOperator, ReadOnly,
    ShuffleMaskElem, ShuffleVectorInst, SyncScope, TerminatorKind, TypedCallInstId, UdivFlags,
    Unverified, VaArgInstId, Value, ValueId, VectorType, Verified,
    is_supported_floating_point_type, lanes,
};

fn capability_of<S: ModuleState>() -> TypeId {
    TypeId::of::<S::Capability>()
}

fn capability<T: CapabilityOf>(_: T) -> TypeId {
    TypeId::of::<T::Capability>()
}

/// An unverified module mints `Mutable` handles and a verified one `ReadOnly`
/// handles — the mapping every `Module::resolve` reads. llvmkit-specific (D8).
#[test]
fn a_modules_state_decides_the_capability_of_its_handles() {
    assert_eq!(capability_of::<Unverified>(), TypeId::of::<Mutable>());
    assert_eq!(capability_of::<Verified>(), TypeId::of::<ReadOnly>());
}

/// A type minted through a `ModuleView` is read-only, and a type reached from
/// it stays read-only — the module view is the read grade of a module,
/// whatever its state. Positive control: the unverified module itself mints
/// `Mutable` types. The view's constructor also takes the `Mutable` element as
/// an operand, which a capability-blind bound would refuse. llvmkit-specific
/// (D1, D8).
#[test]
fn a_type_minted_through_a_module_view_is_read_only() {
    let m = Module::dynamic("m").expect("create test module");
    assert_eq!(capability(m.i32_type()), TypeId::of::<Mutable>());
    assert_eq!(capability(m.as_view().i32_type()), TypeId::of::<ReadOnly>());
    let array = m
        .as_view()
        .array_type(m.i32_type(), 4)
        .expect("an integer is an array element");
    assert_eq!(capability(array), TypeId::of::<ReadOnly>());
    assert_eq!(capability(array.element()), TypeId::of::<ReadOnly>());
}

/// A verified module mints `ReadOnly` values, and a value's type and its
/// erased widening keep the capability. Positive control: the same id viewed
/// through the unverified module is `Mutable`. llvmkit-specific (D1, D8).
#[test]
fn a_verified_modules_values_are_read_only() {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key
        .globals()
        .add_function_dyn(
            "f",
            m.function_type_no_parameters(i32_ty)
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("f");
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::with_folder(&mut key, NoFolder)
        .try_position_at_end(entry)
        .expect("the block is the builder's module's");
    let sum = b
        .int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "s")
        .expect("add");
    assert_eq!(
        capability(m.resolve(sum).expect("live ID")),
        TypeId::of::<Mutable>()
    );
    b.ret(m.resolve(sum).expect("live ID")).expect("ret");
    let m = module.verify().expect("verifies");
    let read = m.resolve(sum).expect("live ID");
    assert_eq!(capability(read), TypeId::of::<ReadOnly>());
    assert_eq!(capability(read.ty()), TypeId::of::<ReadOnly>());
    assert_eq!(capability(read.as_erased()), TypeId::of::<ReadOnly>());
}

/// Reading a value as an operand is not mutating it: a builder admits a
/// `ReadOnly` constant of its own module and re-mints it, and still refuses a
/// `ReadOnly` constant of another module that shares the brand — refused
/// before anything is built. llvmkit-specific (D1, D7).
#[test]
fn a_builder_admits_a_read_only_operand_and_refuses_a_foreign_one() {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key
        .globals()
        .add_function_dyn(
            "f",
            m.function_type_no_parameters(i32_ty)
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("f");
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::with_folder(&mut key, NoFolder)
        .try_position_at_end(entry)
        .expect("the block is the builder's module's");
    let read_only = m.as_view().i32_type().const_int(1_i32);
    assert_eq!(capability(read_only), TypeId::of::<ReadOnly>());
    let other = Module::dynamic("other").expect("create test module");
    let foreign = other.as_view().i32_type().const_int(1_i32);

    let before = format!("{m}");
    let refused = b.int_add::<i32, _, _, _>(foreign, read_only, "bad");
    assert!(
        matches!(refused, Err(IrError::ForeignValueId)),
        "{refused:?}"
    );
    assert_eq!(format!("{m}"), before, "a refused operand must not mutate");

    let sum = b
        .int_add::<i32, _, _, _>(read_only, i32_ty.const_int(2_i32), "s")
        .expect("a read-only operand of this module is admitted");
    b.ret(m.resolve(sum).expect("live ID")).expect("ret");
    let text = format!("{m}");
    assert!(text.contains("%s = add i32 1, 2"), "got:\n{text}");
}

/// A verified module mints `ReadOnly` globals, aliases, ifuncs, functions,
/// typed function facades (fixed-arity and variadic), block walks and comdats
/// — through `view`, `globals` and `comdat` — and what is read off them
/// (initializer, aliasee, resolver, value type, signature, parameters, an
/// intrinsic's descriptor and its overload types, attached comdat) keeps the
/// capability. Positive control: the same handles through the unverified
/// module are `Mutable`. llvmkit-specific (D1, D8).
#[test]
fn a_verified_modules_globals_functions_and_comdats_are_read_only() {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let comdat = key.globals().get_or_insert_comdat("c").expect("comdat");
    let g = key
        .globals()
        .global_builder("g", i32_ty)
        .initializer(i32_ty.const_int(7_i32))
        .comdat(comdat)
        .build()
        .expect("g");
    let alias = key
        .globals()
        .alias_builder(
            "a",
            i32_ty,
            m.resolve(g).expect("live ID").as_global_constant_ptr(),
        )
        .build()
        .expect("a");
    let f = key
        .globals()
        .add_function_dyn(
            "f",
            m.function_type(i32_ty, [i32_ty.as_type()])
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("f");
    // A resolver `Verifier::visitGlobalIFunc` accepts: a definition that
    // returns `ptr`, held through a `ptr` of the ifunc's address space.
    let resolver = key
        .globals()
        .add_function_dyn(
            "resolver",
            m.function_type_no_parameters(m.ptr_type_in::<0>())
                .expect("valid function type"),
            Linkage::Internal,
        )
        .expect("resolver");
    let resolver_entry = m
        .resolve(resolver)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    IrBuilder::with_folder(&mut key, NoFolder)
        .try_position_at_end(resolver_entry)
        .expect("the block is the builder's module's")
        .ret(m.ptr_type_in::<0>().const_null())
        .expect("ret");
    let ifunc = key
        .globals()
        .ifunc_builder(
            "i",
            m.function_type_no_parameters(m.void_type())
                .expect("valid function type"),
            m.resolve(resolver)
                .expect("live ID")
                .as_global_constant_ptr(),
        )
        .build()
        .expect("i");
    let typed = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("t", Linkage::External)
        .expect("t");
    let varargs = key
        .globals()
        .add_typed_varargs_function::<i32, (i32,), _>("v", Linkage::External)
        .expect("v");
    let abs = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.abs.i32")
        .expect("llvm.abs.i32");

    let mutable = TypeId::of::<Mutable>();
    assert_eq!(capability(m.resolve(g).expect("live ID")), mutable);
    assert_eq!(capability(m.resolve(alias).expect("live ID")), mutable);
    assert_eq!(capability(m.resolve(ifunc).expect("live ID")), mutable);
    assert_eq!(capability(m.resolve(f).expect("live ID")), mutable);
    assert_eq!(
        capability(
            m.resolve(f)
                .expect("live ID")
                .basic_blocks()
                .expect("coherent function body")
        ),
        mutable
    );
    assert_eq!(capability(m.resolve(typed).expect("live ID")), mutable);
    assert_eq!(capability(m.resolve(varargs).expect("live ID")), mutable);
    assert_eq!(
        capability(
            m.resolve(abs)
                .expect("live ID")
                .intrinsic_descriptor()
                .expect("descriptor")
        ),
        mutable
    );
    assert_eq!(
        capability(m.globals().expect("coherent globals").next().expect("g")),
        mutable
    );
    assert_eq!(capability(m.comdat("c").expect("c")), mutable);

    let m = module.verify().expect("verifies");
    let read_only = TypeId::of::<ReadOnly>();
    let global = m.resolve(g).expect("live ID");
    assert_eq!(capability(global), read_only);
    assert_eq!(
        capability(
            global
                .initializer()
                .expect("coherent global")
                .expect("init")
        ),
        read_only
    );
    assert_eq!(capability(global.value_type()), read_only);
    assert_eq!(capability(global.comdat().expect("comdat")), read_only);
    assert_eq!(capability(m.globals().next().expect("g")), read_only);
    assert_eq!(capability(m.comdat("c").expect("c")), read_only);
    assert_eq!(capability(m.resolve(alias).expect("live ID")), read_only);
    assert_eq!(
        capability(
            m.resolve(alias)
                .expect("live ID")
                .aliasee()
                .expect("coherent alias")
        ),
        read_only
    );
    assert_eq!(capability(m.resolve(ifunc).expect("live ID")), read_only);
    assert_eq!(
        capability(
            m.resolve(ifunc)
                .expect("live ID")
                .resolver()
                .expect("coherent ifunc")
        ),
        read_only
    );
    assert_eq!(
        capability(m.resolve(ifunc).expect("live ID").value_type()),
        read_only
    );
    let function = m.resolve(f).expect("live ID");
    assert_eq!(capability(function), read_only);
    assert_eq!(
        capability(function.basic_blocks().expect("coherent function body")),
        read_only
    );
    assert_eq!(capability(function.signature()), read_only);
    assert_eq!(capability(function.param(0).expect("param")), read_only);
    assert_eq!(
        capability(function.params().next().expect("param")),
        read_only
    );
    assert_eq!(
        capability(function.param(0).expect("param").parent_function()),
        read_only
    );
    assert_eq!(capability(m.resolve(typed).expect("live ID")), read_only);
    assert_eq!(
        capability(m.resolve(typed).expect("live ID").as_function()),
        read_only
    );
    assert_eq!(capability(m.resolve(varargs).expect("live ID")), read_only);
    assert_eq!(
        capability(m.resolve(varargs).expect("live ID").as_function()),
        read_only
    );
    let descriptor = m
        .resolve(abs)
        .expect("live ID")
        .intrinsic_descriptor()
        .expect("descriptor");
    assert_eq!(capability(descriptor.overloads()[0]), read_only);
    assert_eq!(capability(descriptor), read_only);
}

/// `IntrinsicDescriptor::function_type` and `IntrinsicId::function_type`
/// intern the signature at the capability the module's state grants: a
/// verified module's is `ReadOnly`. Positive control: the unverified module's
/// is `Mutable`. llvmkit-specific (D1, D8).
#[test]
fn an_intrinsic_signature_takes_the_modules_capability() {
    let m = Module::dynamic("m").expect("create test module");
    let i32_ty = m.i32_type().as_type();
    let descriptor = IntrinsicDescriptor::new(IntrinsicId::ABS, [i32_ty]).expect("descriptor");
    let mutable = TypeId::of::<Mutable>();
    assert_eq!(
        capability(descriptor.function_type(&m).expect("signature")),
        mutable
    );
    assert_eq!(
        capability(
            IntrinsicId::ABS
                .function_type(&m, &[i32_ty])
                .expect("signature")
        ),
        mutable
    );

    let m = m.verify().expect("verifies");
    let i32_ty = m.as_view().i32_type().as_type();
    let descriptor = IntrinsicDescriptor::new(IntrinsicId::ABS, [i32_ty]).expect("descriptor");
    let read_only = TypeId::of::<ReadOnly>();
    assert_eq!(
        capability(descriptor.function_type(&m).expect("signature")),
        read_only
    );
    assert_eq!(
        capability(
            IntrinsicId::ABS
                .function_type(&m, &[i32_ty])
                .expect("signature")
        ),
        read_only
    );
}

/// A value type is an operand, not something mutated: `global_builder`,
/// `alias_builder`, `ifunc_builder`, `add_global_uninitialized` and
/// `add_external_global` admit a `ReadOnly` type of their own module (minted
/// through the module view) and install the global, and still refuse a
/// `ReadOnly` type of another module that shares the brand with
/// `IrError::ForeignType`, installing nothing. llvmkit-specific (D1, D7).
#[test]
fn the_global_builders_admit_a_read_only_value_type_and_refuse_a_foreign_one() {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let other = Module::dynamic("other").expect("create test module");
    let own = m.as_view().i32_type();
    let foreign = other.as_view().i32_type();
    assert_eq!(capability(own), TypeId::of::<ReadOnly>());
    let target = key
        .globals()
        .add_global("target", m.i32_type().const_int(0_i32))
        .expect("target");
    let pointer = m.resolve(target).expect("live ID").as_global_constant_ptr();

    let refused = key.globals().global_builder("g", foreign).build();
    assert!(matches!(refused, Err(IrError::ForeignType)), "{refused:?}");
    let refused = key.globals().alias_builder("a", foreign, pointer).build();
    assert!(matches!(refused, Err(IrError::ForeignType)), "{refused:?}");
    let refused = key.globals().ifunc_builder("i", foreign, pointer).build();
    assert!(matches!(refused, Err(IrError::ForeignType)), "{refused:?}");
    let refused = key.globals().add_global_uninitialized("u", foreign);
    assert!(matches!(refused, Err(IrError::ForeignType)), "{refused:?}");
    let refused = key.globals().add_external_global("e", foreign);
    assert!(matches!(refused, Err(IrError::ForeignType)), "{refused:?}");
    assert!(m.global("g").is_none() && m.alias("a").is_none() && m.ifunc("i").is_none());
    assert!(m.global("u").is_none() && m.global("e").is_none());

    let g = key.globals().global_builder("g", own).build().expect("g");
    let a = key
        .globals()
        .alias_builder("a", own, pointer)
        .build()
        .expect("a");
    let i = key
        .globals()
        .ifunc_builder("i", own, pointer)
        .build()
        .expect("i");
    let u = key.globals().add_global_uninitialized("u", own).expect("u");
    let e = key.globals().add_external_global("e", own).expect("e");
    let i32_ty = m.i32_type().as_type();
    assert_eq!(m.resolve(g).expect("live ID").value_type(), i32_ty);
    assert_eq!(m.resolve(a).expect("live ID").value_type(), i32_ty);
    assert_eq!(m.resolve(i).expect("live ID").value_type(), i32_ty);
    assert_eq!(m.resolve(u).expect("live ID").value_type(), i32_ty);
    assert_eq!(m.resolve(e).expect("live ID").value_type(), i32_ty);
}

/// Naming a function as a callee is not mutating it: a builder admits a
/// `ReadOnly` function of its own module and re-mints it, and still refuses a
/// `ReadOnly` function of another module that shares the brand — refused
/// before anything is built. llvmkit-specific (D1, D7).
#[test]
fn a_builder_admits_a_read_only_callee_and_refuses_a_foreign_one() {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let callee = key
        .globals()
        .add_function_dyn(
            "callee",
            m.function_type_no_parameters(i32_ty)
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("callee");
    let f = key
        .globals()
        .add_function_dyn(
            "f",
            m.function_type_no_parameters(i32_ty)
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("f");
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::with_folder(&mut key, NoFolder)
        .try_position_at_end(entry)
        .expect("the block is the builder's module's");
    let read_only = m.resolve(callee).expect("live ID").read_only();
    assert_eq!(capability(read_only), TypeId::of::<ReadOnly>());
    let mut other_owner = Module::dynamic("other").expect("create test module");
    let mut other_layout = other_owner.layout_token();
    let other = other_layout.module();
    let other_callee = other_layout
        .globals()
        .add_function_dyn(
            "callee",
            other
                .function_type_no_parameters(other.i32_type())
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("other callee");
    let foreign = other.resolve(other_callee).expect("live ID").read_only();

    let before = format!("{m}");
    let refused = b.call_dyn::<Dyn, _, _, _, _>(foreign, Vec::<Value<'_, DynBrand>>::new(), "bad");
    assert!(
        matches!(refused, Err(IrError::ForeignValueId)),
        "{refused:?}"
    );
    assert_eq!(format!("{m}"), before, "a refused callee must not mutate");

    b.call_dyn::<Dyn, _, _, _, _>(read_only, Vec::<Value<'_, DynBrand>>::new(), "r")
        .expect("a read-only callee of this module is admitted");
    let text = format!("{m}");
    assert!(text.contains("%r = call i32 @callee()"), "got:\n{text}");
}

/// The block and instruction ids of [`instruction_routes`]' module, one per
/// id kind `Module::resolve` resolves in that family.
struct InstructionIds {
    block: BlockId<Dyn, DynBrand>,
    call: CallInstId<i32, DynBrand>,
    typed_call: TypedCallInstId<i32, DynBrand>,
    intrinsic: IntrinsicInstId<Dyn, DynBrand>,
    int_phi: PhiInstId<IntDyn, DynBrand>,
    fp_phi: FpPhiInstId<FloatDyn, DynBrand>,
    pointer_phi: PointerPhiInstId<llvmkit_ir::SpaceDyn, DynBrand>,
    other_phi: OtherPhiInstId<DynBrand>,
    freeze: FreezeInstId<DynBrand>,
    va_arg: VaArgInstId<DynBrand>,
    atomicrmw: AtomicRmwInstId<DynBrand>,
    cmpxchg: AtomicCmpXchgInstId<DynBrand>,
    /// `@f`'s pointer parameter, which the memory instructions use.
    pointer: ValueId<DynBrand>,
    /// `@f` itself, whose blocks the function routes walk.
    function: FunctionId<Dyn, DynBrand>,
}

/// The capability the reader routes named here hand back from `m`, keyed by
/// route: `view` of each id in `ids`, a value's
/// `users()`, `InstructionView::try_from` a value, the `kind()` and
/// `terminator_kind()` payloads, and an operand. A viewed block id is a
/// `BasicBlockLabel`; the branch route below goes on from it through
/// `to_erased`. Then the routes that pass through a function, which close
/// only once both functions and blocks carry the capability: a function's
/// `entry_block` and `basic_blocks`, a block's `parent_function`, and a call's
/// `classify_callee` and its `callee()` narrowed by `FunctionValue::try_from`.
/// (An operand naming a global is llvmkit's interned `ptr @g` wrapper, which
/// `GlobalVariable::try_from` refuses — `docs/divergences.md` D3 — so no route
/// narrows an operand back to a global to assert.)
fn instruction_routes<S: ModuleState>(
    m: &Module<DynBrand, S>,
    ids: &InstructionIds,
) -> Result<Vec<(&'static str, TypeId)>, IrError> {
    let mut routes = vec![
        (
            "view(BlockId)",
            capability(m.resolve(ids.block).expect("live ID")),
        ),
        (
            "view(CallInstId)",
            capability(m.resolve(ids.call).expect("live ID")),
        ),
        (
            "view(TypedCallInstId)",
            capability(m.resolve(ids.typed_call).expect("live ID")),
        ),
        (
            "view(IntrinsicInstId)",
            capability(m.resolve(ids.intrinsic).expect("live ID")),
        ),
        (
            "view(PhiInstId)",
            capability(m.resolve(ids.int_phi).expect("live ID")),
        ),
        (
            "view(FpPhiInstId)",
            capability(m.resolve(ids.fp_phi).expect("live ID")),
        ),
        (
            "view(PointerPhiInstId)",
            capability(m.resolve(ids.pointer_phi).expect("live ID")),
        ),
        (
            "view(OtherPhiInstId)",
            capability(m.resolve(ids.other_phi).expect("live ID")),
        ),
        (
            "view(FreezeInstId)",
            capability(m.resolve(ids.freeze).expect("live ID")),
        ),
        (
            "view(VaArgInstId)",
            capability(m.resolve(ids.va_arg).expect("live ID")),
        ),
        (
            "view(AtomicRmwInstId)",
            capability(m.resolve(ids.atomicrmw).expect("live ID")),
        ),
        (
            "view(AtomicCmpXchgInstId)",
            capability(m.resolve(ids.cmpxchg).expect("live ID")),
        ),
    ];
    let user = m
        .resolve(ids.pointer)
        .expect("live ID")
        .users()?
        .next()
        .expect("the pointer has users");
    routes.push(("Value::users", capability(user)));
    let frozen = InstructionView::try_from(m.resolve(ids.freeze).expect("live ID").to_erased())
        .expect("a freeze is an instruction");
    routes.push(("InstructionView::try_from", capability(frozen)));
    let Some(InstructionKind::Freeze(freeze)) = frozen.kind() else {
        panic!("the freeze classifies as a freeze");
    };
    routes.push(("InstructionView::kind payload", capability(freeze)));
    routes.push(("FreezeInst::operand", capability(freeze.operand())));
    let source = frozen
        .classify()
        .operand_occurrence(OperandRole::Source)?
        .expect("a freeze has a source");
    routes.push(("Classified::operand_occurrence", capability(source)));
    routes.push(("Use::user", capability(source.user())));
    routes.push(("Use::erased_operand", capability(source.erased_operand())));
    let branch = m
        .resolve(ids.block)
        .expect("live ID")
        .to_erased()
        .users()?
        .next()
        .expect("the join block is a branch target");
    let Some(TerminatorKind::Br(branch)) = branch.terminator_kind() else {
        panic!("the join block's user is a branch");
    };
    routes.push((
        "InstructionView::terminator_kind payload",
        capability(branch),
    ));

    let function = m.resolve(ids.function).expect("live ID");
    let entry = function
        .entry_block()
        .expect("coherent function body")
        .expect("@f has an entry block");
    let parent = entry.parent_function()?.expect("the entry is attached");
    routes.push(("FunctionValue::entry_block", capability(entry)));
    routes.push((
        "FunctionValue::basic_blocks",
        capability(
            function
                .basic_blocks()
                .expect("coherent function body")
                .next()
                .expect("@f has blocks"),
        ),
    ));
    routes.push(("BasicBlock::parent_function", capability(parent)));
    let Callee::Direct(direct) = m.resolve(ids.call).expect("live ID").classify_callee() else {
        panic!("@callee is called directly");
    };
    routes.push(("CallInst::classify_callee", capability(direct)));
    let callee = FunctionValue::try_from(m.resolve(ids.call).expect("live ID").callee())
        .expect("the callee is a function");
    routes.push((
        "CallInst::callee -> FunctionValue::try_from",
        capability(callee),
    ));
    Ok(routes)
}

/// The capability a pass context's `BasicBlockView` walk of `@f`'s entry hands
/// back from `m`, named by route: its instructions, its placement witnesses
/// and its terminator.
fn block_view_routes<S: ModuleState>(m: &Module<DynBrand, S>) -> [(&'static str, TypeId); 3] {
    let block = m
        .as_view()
        .functions()
        .expect("coherent function list")
        .find(|function| function.name().as_deref() == Some("f"))
        .and_then(|function| function.entry_block().expect("coherent function body"))
        .expect("@f has an entry block");
    [
        (
            "BasicBlockView::instructions",
            capability(
                block
                    .instructions()
                    .expect("live block")
                    .next()
                    .expect("not empty"),
            ),
        ),
        (
            "BasicBlockView::placed_instructions",
            capability(
                block
                    .placed_instructions()
                    .expect("live block")
                    .next()
                    .expect("not empty"),
            ),
        ),
        (
            "BasicBlockView terminator",
            capability(
                block
                    .instructions()
                    .expect("live block")
                    .next_back()
                    .expect("not empty"),
            ),
        ),
    ]
}

/// A verified module mints `ReadOnly` blocks and instructions on the reader
/// routes this test names: `view` of a block id and of the call, typed-call,
/// intrinsic, four phi, freeze, `va_arg`, `atomicrmw` and `cmpxchg` ids, a
/// value's `users()`, `InstructionView::try_from`, the `kind()` /
/// `terminator_kind()` payloads and an operand, and the routes through a
/// function: its blocks, a block's parent and a call's callee — and a pass
/// context's
/// `BasicBlockView` hands out `ReadOnly` instructions, placement witnesses and
/// terminator. Positive control: the same routes through the unverified
/// module, the `BasicBlockView` ones aside, are `Mutable`. A `BasicBlockView`
/// is `ReadOnly` whatever its module's state, so it is asserted on both.
/// llvmkit-specific (D1, D8).
#[test]
fn a_verified_modules_blocks_and_instructions_are_read_only() -> Result<(), IrError> {
    let mut module = Module::dynamic("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i1_ty = m.bool_type();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let vec_ty = VectorType::of(i32_ty, lanes::<2>());
    let callee = key
        .globals()
        .add_typed_function::<i32, (), _>("callee", Linkage::External)?;
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type(m.void_type().as_type(), [ptr_ty.as_type()])?,
        Linkage::External,
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let (join, params) = IrBuilder::new_for::<Dyn>(&mut key).append_block_with_params(
        m.resolve(f)?,
        &[
            i32_ty.as_type(),
            f32_ty.as_type(),
            ptr_ty.as_type(),
            vec_ty.as_type(),
        ],
        "join",
    )?;
    let block = join.id();
    let mut b = IrBuilder::with_folder(&mut key, NoFolder).try_position_at_end(entry)?;
    let pointer: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let call = b.call_dyn(callee.as_function(), Vec::<Value<'_, _>>::new(), "c")?;
    let typed_call = b.call(callee, (), "t")?;
    let intrinsic = b.intrinsic_call_by_id(
        IntrinsicId::ABS,
        "llvm.abs.i32",
        [
            i32_ty.const_int(-1_i32).as_erased(),
            i1_ty.const_int(false).as_erased(),
        ],
        "abs",
    )?;
    let freeze = b.freeze(i32_ty.const_int(1_i32), "fr")?;
    let va_arg = b.va_arg(pointer, i32_ty.as_type(), "va")?;
    let atomicrmw = b.atomicrmw(
        AtomicRmwBinOp::Xchg,
        pointer,
        i32_ty.const_int(1_i32),
        AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System),
        "rmw",
    )?;
    let cmpxchg = b.atomic_cmpxchg(
        pointer,
        i32_ty.const_int(0_i32),
        i32_ty.const_int(1_i32),
        AtomicCmpXchgConfig::new(
            CmpXchgSuccessOrdering::Monotonic,
            CmpXchgFailureOrdering::Monotonic,
            SyncScope::System,
        ),
        "cx",
    )?;
    b.br_with_args(
        block,
        &[
            i32_ty.const_int(7_i32).as_erased(),
            f32_ty.const_float(1.0_f32).as_erased(),
            pointer.as_erased(),
            vec_ty.as_type().poison().as_erased(),
        ],
    )?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(join)?
        .ret_void()?;
    let phi = |index: usize| {
        InstructionView::try_from(params[index])
            .ok()
            .and_then(|parameter| parameter.kind())
    };
    let Some(InstructionKind::Phi(PhiKind::Int(int_phi))) = phi(0) else {
        panic!("the i32 parameter is an int phi");
    };
    let Some(InstructionKind::Phi(PhiKind::Fp(fp_phi))) = phi(1) else {
        panic!("the float parameter is a float phi");
    };
    let Some(InstructionKind::Phi(PhiKind::Ptr(pointer_phi))) = phi(2) else {
        panic!("the ptr parameter is a pointer phi");
    };
    let Some(InstructionKind::Phi(PhiKind::Other(other_phi))) = phi(3) else {
        panic!("the vector parameter is an other phi");
    };
    let ids = InstructionIds {
        block,
        call,
        typed_call,
        intrinsic,
        int_phi: int_phi.id(),
        fp_phi: fp_phi.id(),
        pointer_phi: pointer_phi.id(),
        other_phi: other_phi.id(),
        freeze,
        va_arg,
        atomicrmw,
        cmpxchg,
        pointer: pointer.as_erased().id(),
        function: f,
    };

    // Positive control: through the unverified module every route but the
    // pass context's block view is `Mutable`.
    for (route, seen) in instruction_routes(m, &ids)? {
        assert_eq!(
            seen,
            TypeId::of::<Mutable>(),
            "{route} on an unverified module"
        );
    }
    for (route, seen) in block_view_routes(m) {
        assert_eq!(
            seen,
            TypeId::of::<ReadOnly>(),
            "{route} on an unverified module"
        );
    }

    let m = module.verify()?;
    for (route, seen) in instruction_routes(&m, &ids)? {
        assert_eq!(
            seen,
            TypeId::of::<ReadOnly>(),
            "{route} on a verified module"
        );
    }
    for (route, seen) in block_view_routes(&m) {
        assert_eq!(
            seen,
            TypeId::of::<ReadOnly>(),
            "{route} on a verified module"
        );
    }
    Ok(())
}

/// These read-only predicates take each operand at its own capability and
/// answer as they do on `Mutable` operands:
/// `ShuffleVectorInst::is_valid_operands` and
/// `is_valid_operands_with_constant_mask` with `Mutable` and `ReadOnly`
/// operands mixed, `is_supported_floating_point_type` on a `ReadOnly` type,
/// and the `OverflowingBinaryOperator` / `PossiblyExactOperator` impls on the
/// `ReadOnly` views a verified module mints. llvmkit-specific (D1, D8):
/// upstream's predicates take a `const Value *` or a `Type *`, which carry no
/// capability.
#[test]
fn read_only_predicates_take_each_operand_at_its_own_capability() -> Result<(), IrError> {
    let mut module = Module::dynamic("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let vec_ty = VectorType::of(i32_ty, lanes::<2>());

    // `shufflevector <2 x i32> %v1, <2 x i32> %v2, <2 x i32> <i32 0, i32 3>`.
    let v1 = vec_ty.as_type().poison().as_erased();
    let v2 = vec_ty.as_type().poison().as_erased();
    let lanes = [ShuffleMaskElem::Lane(0), ShuffleMaskElem::Lane(3)];
    let mask = vec_ty
        .const_vector(
            key.constants(),
            [i32_ty.const_int(0_i32), i32_ty.const_int(3_i32)],
        )?
        .as_erased();
    assert!(ShuffleVectorInst::is_valid_operands(v1, v2, &lanes));
    assert!(ShuffleVectorInst::is_valid_operands(
        v1,
        v2.read_only(),
        &lanes
    ));
    assert!(ShuffleVectorInst::is_valid_operands_with_constant_mask(
        v1, v2, mask
    ));
    assert!(ShuffleVectorInst::is_valid_operands_with_constant_mask(
        v1.read_only(),
        v2,
        mask.read_only()
    ));
    // Lane 4 is past the two operands' four lanes, whatever their capability.
    let out_of_range = [ShuffleMaskElem::Lane(0), ShuffleMaskElem::Lane(4)];
    assert!(!ShuffleVectorInst::is_valid_operands(
        v1,
        v2.read_only(),
        &out_of_range
    ));

    assert!(is_supported_floating_point_type(f32_ty.as_type()));
    assert!(is_supported_floating_point_type(
        f32_ty.as_type().read_only()
    ));
    assert!(!is_supported_floating_point_type(
        i32_ty.as_type().read_only()
    ));

    // `add nuw` and `udiv exact`, then read back through the verified module.
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?,
        Linkage::External,
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let sum = b.int_add_with_flags(lhs, rhs, AddFlags::new().nuw(), "sum")?;
    let quotient = b.int_udiv_with_flags(m.resolve(sum)?, rhs, UdivFlags::new().exact(), "q")?;
    b.ret(m.resolve(quotient)?)?;
    let m = module.verify()?;

    let Some(InstructionKind::Add(llvmkit_ir::ScalarOrVector::Scalar(add))) =
        InstructionView::try_from(m.resolve(sum)?.as_erased())?.kind()
    else {
        panic!("%sum is an add");
    };
    assert_eq!(capability(add), TypeId::of::<ReadOnly>());
    assert!(OverflowingBinaryOperator::has_no_unsigned_wrap(add));
    assert!(!OverflowingBinaryOperator::has_no_signed_wrap(add));
    let Some(InstructionKind::Udiv(llvmkit_ir::ScalarOrVector::Scalar(udiv))) =
        InstructionView::try_from(m.resolve(quotient)?.as_erased())?.kind()
    else {
        panic!("%q is a udiv");
    };
    assert_eq!(capability(udiv), TypeId::of::<ReadOnly>());
    assert!(PossiblyExactOperator::is_exact(&udiv));
    Ok(())
}

/// The function-level analyses read a function of either capability and answer
/// the same: `DominatorTree::new` / `recalculate` and `FunctionCfg::new` on a
/// verified module's `ReadOnly` function agree with the same entries on the
/// `Mutable` function they were built from, over a diamond with an unreachable
/// block. llvmkit-specific (D1, D8): upstream's analyses take a `Function &`,
/// which carries no capability.
#[test]
fn the_function_analyses_read_a_function_of_either_capability() -> Result<(), IrError> {
    use llvmkit_ir::{DominatorTree, FunctionCfg, IntPredicate};

    let mut module = Module::dynamic("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type(i32_ty, [i32_ty.as_type()])?,
        Linkage::External,
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let then_block = m.resolve(f)?.append_basic_block(&mut key, "then")?;
    let else_block = m.resolve(f)?.append_basic_block(&mut key, "else")?;
    let join = m.resolve(f)?.append_basic_block(&mut key, "join")?;
    let dead = m.resolve(f)?.append_basic_block(&mut key, "dead")?;
    let blocks = [
        entry.id(),
        then_block.id(),
        else_block.id(),
        join.id(),
        dead.id(),
    ];
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
    let cond = b.int_cmp(IntPredicate::Eq, x, 0_i32, "cond")?;
    b.cond_br(cond, blocks[1], blocks[2])?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(then_block)?
        .br(blocks[3])?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(else_block)?
        .br(blocks[3])?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(join)?
        .ret(x)?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(dead)?
        .ret(x)?;

    let mutable_tree = DominatorTree::new(m.resolve(f)?)?;
    // A CFG snapshot borrows its module, so read the `Mutable` one out before
    // verification consumes the module.
    let mutable_cfg = FunctionCfg::new(m.resolve(f)?)?;
    let mutable_edges: Vec<_> = mutable_cfg
        .edges()
        .map(|edge| (edge.start(), edge.end()))
        .collect();
    let mutable_adjacency = blocks.map(|block| {
        (
            mutable_cfg.successors(block).collect::<Vec<_>>(),
            mutable_cfg.predecessors(block).collect::<Vec<_>>(),
        )
    });
    drop(mutable_cfg);
    let m = module.verify()?;
    let function = m.resolve(f)?;
    assert_eq!(capability(function), TypeId::of::<ReadOnly>());
    let read_only_tree = DominatorTree::new(function)?;
    let mut recalculated = DominatorTree::new(function)?;
    recalculated.recalculate(function)?;
    let read_only_cfg = FunctionCfg::new(function)?;

    assert_eq!(read_only_cfg.function(), f);
    let read_only_edges: Vec<_> = read_only_cfg
        .edges()
        .map(|edge| (edge.start(), edge.end()))
        .collect();
    assert_eq!(read_only_edges, mutable_edges);
    assert_eq!(
        read_only_edges.len(),
        4,
        "entry→then, entry→else, then→join, else→join"
    );
    for (block, (successors, predecessors)) in blocks.into_iter().zip(&mutable_adjacency) {
        assert_eq!(
            &read_only_cfg.successors(block).collect::<Vec<_>>(),
            successors
        );
        assert_eq!(
            &read_only_cfg.predecessors(block).collect::<Vec<_>>(),
            predecessors
        );
        for tree in [&read_only_tree, &recalculated] {
            assert_eq!(
                tree.is_reachable_from_entry(block),
                mutable_tree.is_reachable_from_entry(block)
            );
            for other in blocks {
                assert_eq!(
                    tree.dominates_block(block, other),
                    mutable_tree.dominates_block(block, other)
                );
            }
        }
    }
    assert!(!read_only_tree.is_reachable_from_entry(blocks[4]));
    assert!(read_only_tree.dominates_block(blocks[0], blocks[3]));
    assert!(!read_only_tree.dominates_block(blocks[1], blocks[3]));
    Ok(())
}

/// Every instruction view an `Inspect` pass reaches is `ReadOnly` — the
/// guarantee that keeps a read-only rung read-only once mutators stop asking
/// for a token. The pass is taken by value, so it records into a vector the
/// test shares. llvmkit-specific (D1, D8): upstream's passes have no
/// capability grading.
#[test]
fn an_inspect_pass_sees_only_read_only_instruction_views() {
    use core::cell::RefCell;
    use llvmkit_ir::{
        Analyses, FnCx, FnReport, FunctionPass, Inspect, IrResult, ModuleBrand, run_function_pass,
    };
    use std::rc::Rc;

    struct RecordCapabilities(Rc<RefCell<Vec<TypeId>>>);

    impl<B: ModuleBrand> FunctionPass<B> for RecordCapabilities {
        type Access = Inspect;
        type Requires = ();
        const NAME: &'static str = "record-capabilities";

        fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, Inspect, ()>) -> IrResult<FnReport<B>>
        where
            'ctx: 'm,
            Self: 'ctx,
        {
            // Both checked walks project read-only instruction views.
            for block in cx
                .function()
                .basic_blocks()
                .expect("coherent function body")
            {
                for instruction in block.instructions()? {
                    self.0.borrow_mut().push(capability(instruction));
                }
                for placed in block.placed_instructions()? {
                    self.0.borrow_mut().push(capability(placed.instruction()));
                }
            }
            Ok(cx.done())
        }
    }

    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key
        .globals()
        .add_function_dyn(
            "f",
            m.function_type_no_parameters(i32_ty)
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("f");
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::with_folder(&mut key, NoFolder)
        .try_position_at_end(entry)
        .expect("the block is the builder's module's");
    let sum = b
        .int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "s")
        .expect("add");
    b.ret(m.resolve(sum).expect("live ID")).expect("ret");
    let verified = module.verify().expect("verifies");

    let recorded = Rc::new(RefCell::new(Vec::new()));
    let mut analyses = Analyses::new();
    run_function_pass(
        RecordCapabilities(recorded.clone()),
        verified,
        f,
        &mut analyses,
    )
    .expect("runs");
    let recorded = recorded.borrow();
    assert_eq!(recorded.len(), 4, "the add and the ret, by each walk");
    assert!(
        recorded.iter().all(|id| *id == TypeId::of::<ReadOnly>()),
        "{recorded:?}"
    );
}

/// The value-tracking analyses read values of either capability and answer
/// alike, and what one hands back keeps the capability of the value it was
/// asked about. `compute_known_bits`, `match_select_pattern` and
/// `is_guaranteed_to_transfer_execution_to_successor` run on a module's
/// `Mutable` handles and, once it is verified, on its `ReadOnly` ones; then an
/// `Inspect` pass feeds its `BasicBlockView` walk straight to
/// `AssumptionCache::new` and `compute_known_bits` — the routes that read
/// through a laundering door before. llvmkit-specific (D1, D8): upstream's
/// analyses take a `const Value *`, which carries no capability.
#[test]
fn the_value_tracking_analyses_read_values_of_either_capability() -> Result<(), IrError> {
    use core::cell::RefCell;
    use llvmkit_ir::{
        Analyses, AssumptionCache, FnCx, FnReport, FunctionPass, Inspect, IntPredicate, IrResult,
        ModuleBrand, SelectPatternFlavor, ValueTrackingQuery, compute_known_bits,
        is_guaranteed_to_transfer_execution_to_successor, match_select_pattern, run_function_pass,
    };
    use std::rc::Rc;

    struct KnownBitsOfTheWalk(Rc<RefCell<Vec<u32>>>);

    impl<B: ModuleBrand> FunctionPass<B> for KnownBitsOfTheWalk {
        type Access = Inspect;
        type Requires = ();
        const NAME: &'static str = "known-bits-of-the-walk";

        fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, Inspect, ()>) -> IrResult<FnReport<B>>
        where
            'ctx: 'm,
            Self: 'ctx,
        {
            let function = cx.function();
            let assumptions = AssumptionCache::new(function)?;
            let data_layout = function.module().data_layout();
            let query = ValueTrackingQuery::new(&data_layout).with_assumptions(&assumptions);
            for block in function.basic_blocks().expect("coherent function body") {
                for instruction in block.instructions()? {
                    if instruction.name().as_deref() == Some("masked") {
                        let known = compute_known_bits(instruction.to_erased(), &query)?;
                        self.0.borrow_mut().push(known.count_min_leading_zeros());
                    }
                }
            }
            Ok(cx.done())
        }
    }

    let mut module = Module::dynamic("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?,
        Linkage::External,
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).try_position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let y: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    // `%masked = and i32 %x, 255`: its top 24 bits are known zero.
    let masked = b.int_and(x, i32_ty.const_int(255_i32), "masked")?;
    // `%min = select (icmp slt %x, %y), %x, %y`: an `smin` of the parameters.
    let less = b.int_cmp(IntPredicate::Slt, x, y, "less")?;
    let min = b.select(less, x, y, "min")?;
    let sum = b.int_add(m.resolve(masked)?, m.resolve(min)?, "sum")?;
    b.ret(m.resolve(sum)?)?;

    // The answers on the `Mutable` handles, kept as data: the handles borrow
    // the module that verification consumes.
    let (mutable_known, mutable_operands) = {
        let data_layout = m.data_layout();
        let query: ValueTrackingQuery<'_, '_, DynBrand> = ValueTrackingQuery::new(&data_layout);
        let known = compute_known_bits(m.resolve(masked)?.as_erased(), &query)?;
        let matched = match_select_pattern(m.resolve(min)?.as_erased(), false, &query, 0)?
            .expect("%min is an smin");
        assert_eq!(capability(matched.lhs), TypeId::of::<Mutable>());
        (known, (matched.lhs.id(), matched.rhs.id()))
    };
    assert_eq!(mutable_known.count_min_leading_zeros(), 24);

    let verified = module.verify()?;
    {
        let data_layout = verified.data_layout();
        let query: ValueTrackingQuery<'_, '_, DynBrand> = ValueTrackingQuery::new(&data_layout);
        let masked = verified.resolve(masked)?.as_erased();
        assert_eq!(capability(masked), TypeId::of::<ReadOnly>());
        assert_eq!(compute_known_bits(masked, &query)?, mutable_known);
        let matched = match_select_pattern(verified.resolve(min)?.as_erased(), false, &query, 0)?
            .expect("%min is an smin");
        assert_eq!(matched.result.flavor, SelectPatternFlavor::Smin);
        assert_eq!(capability(matched.lhs), TypeId::of::<ReadOnly>());
        assert_eq!((matched.lhs.id(), matched.rhs.id()), mutable_operands);
        assert!(is_guaranteed_to_transfer_execution_to_successor(
            &InstructionView::try_from(masked)?
        ));
    }

    let recorded = Rc::new(RefCell::new(Vec::new()));
    let mut analyses = Analyses::new();
    run_function_pass(
        KnownBitsOfTheWalk(recorded.clone()),
        verified,
        f,
        &mut analyses,
    )?;
    assert_eq!(*recorded.borrow(), [24]);
    Ok(())
}

/// A typed facade's parameters and a typed call's result come back at the
/// facade's and the call's capability — `ReadOnly` from a verified module —
/// and the authoring entries that only name a function (`ConstantWriter::no_cfi`,
/// `dso_local_equivalent`, `block_address`, `IrBuilder::append_block_typed`,
/// `append_block_with_params`, `position_past_allocas` and
/// `SsaState::for_function`) accept a `ReadOnly` function of their own module,
/// while an entry that admits it refuses one of another module; and
/// `append_block_with_params` / `append_block_with_named_params` take
/// `ReadOnly` parameter types, as a `ReshapeCfg` pass's view mints them.
/// llvmkit-specific (D1, D8): upstream's `Function *` carries no capability.
#[test]
fn typed_values_keep_the_capability_and_authoring_entries_take_either() -> Result<(), IrError> {
    use llvmkit_ir::SsaState;

    let mut module = Module::dynamic("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function::<i32, (i32, i32), _>("callee", Linkage::External)?;
    let caller = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("caller", Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<i32>(&mut key).try_position_at_end(entry)?;
    let (x,) = m.resolve(caller)?.params();
    assert_eq!(capability(x), TypeId::of::<Mutable>());
    let call = b.call(callee, (x, m.i32_type().const_int(1_i32)), "r")?;
    let r = b.resolve(call)?.result();
    assert_eq!(capability(r), TypeId::of::<Mutable>());
    b.ret(r)?;

    // `@g`, `@k` and `@h` are each named only through a `ReadOnly` handle of
    // this same module.
    let g = key
        .globals()
        .add_typed_function::<(), (), _>("g", Linkage::External)?;
    let g_read_only = m.resolve(g)?.as_function().read_only();
    // An empty slice names no capability, so it spells one.
    let no_parameters: &[llvmkit_ir::Type<'_, DynBrand, ReadOnly>] = &[];
    let (body, _) = IrBuilder::new_for::<()>(&mut key).append_block_with_params(
        g_read_only,
        no_parameters,
        "body",
    )?;
    let address = key.constants().block_address(g_read_only, &body)?;
    IrBuilder::new_for::<()>(&mut key)
        .try_position_at_end(body)?
        .ret_void()?;
    let _past_allocas = IrBuilder::new_for::<()>(&mut key).position_past_allocas(g_read_only)?;
    assert!(
        address.to_string().contains("blockaddress(@g, %body)"),
        "{address}"
    );
    let no_cfi = key.constants().no_cfi(g_read_only.as_dyn())?;
    assert!(no_cfi.to_string().contains("no_cfi @g"), "{no_cfi}");
    let equivalent = key.constants().dso_local_equivalent(g_read_only.as_dyn())?;
    assert!(
        equivalent.to_string().contains("dso_local_equivalent @g"),
        "{equivalent}"
    );
    let k = key
        .globals()
        .add_typed_function::<(), (), _>("k", Linkage::External)?;
    let (k_body, ()) = IrBuilder::new_for::<()>(&mut key)
        .append_block_typed::<(), _, _>(m.resolve(k)?.as_function().read_only(), "body")?;
    IrBuilder::new_for::<()>(&mut key)
        .try_position_at_end(k_body)?
        .ret_void()?;
    let h = key
        .globals()
        .add_typed_function::<(), (), _>("h", Linkage::External)?;
    SsaState::for_function(m, m.resolve(h)?.as_function().read_only())?;

    // Block parameter types of either capability: a view mints `ReadOnly`
    // ones, and a `ReshapeCfg` pass holds no module token to re-mint them. In
    // a module of its own, which is never verified — the blocks stay
    // unterminated.
    let mut scratch_module = Module::dynamic("scratch")?;
    let mut scratch_key = scratch_module.layout_token();
    let scratch = scratch_key.module();
    let p = scratch_key
        .globals()
        .add_typed_function::<(), (), _>("p", Linkage::External)?;
    let read_only_i32 = scratch.as_view().i32_type();
    assert_eq!(capability(read_only_i32), TypeId::of::<ReadOnly>());
    let (_, parameters) = IrBuilder::new_for::<()>(&mut scratch_key).append_block_with_params(
        scratch.resolve(p)?.as_function(),
        &[read_only_i32.as_type()],
        "join",
    )?;
    assert_eq!(parameters.len(), 1);
    let (_, parameters) = IrBuilder::new_for::<()>(&mut scratch_key)
        .append_block_with_named_params(
            scratch.resolve(p)?.as_function(),
            [(read_only_i32.as_type(), "x")],
            "named",
        )?;
    assert_eq!(parameters.len(), 1);
    assert!(scratch.to_string().contains("%x = phi i32"), "{scratch}");

    // Admitting is still checking: a function of another module is refused,
    // whatever its capability.
    let mut other = Module::dynamic("other")?;
    let foreign = other
        .layout_token()
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let refused = IrBuilder::new_for::<()>(&mut key)
        .append_block_typed::<(), _, _>(other.resolve(foreign)?.as_function().read_only(), "x");
    assert!(
        matches!(refused, Err(IrError::ForeignValueId)),
        "{refused:?}"
    );

    let verified = module.verify()?;
    let (x,) = verified.resolve(caller)?.params();
    assert_eq!(capability(x), TypeId::of::<ReadOnly>());
    assert_eq!(
        capability(verified.resolve(call)?.result()),
        TypeId::of::<ReadOnly>()
    );
    Ok(())
}

/// A `PatchBody` pass builds with a type it read through `patch.module()` —
/// `ReadOnly`, like every handle a pass context hands out, the body's blocks
/// from `patch.function_mut()` included — and the builder admits it at its own
/// reference. `Module::admit_type` does the same for an entry that takes a
/// `Mutable` type; both refuse a type of another module. llvmkit-specific (D1,
/// D8): upstream's `Type *` carries no capability.
#[test]
fn a_patch_body_pass_builds_with_a_type_read_through_its_view() -> Result<(), IrError> {
    use core::cell::RefCell;
    use llvmkit_ir::{
        Analyses, FnCx, FnReport, FunctionPass, InsertPoint, IntValueId, IrResult, ModuleBrand,
        PatchBody, run_function_pass,
    };
    use std::rc::Rc;

    struct TruncateParameter<B: ModuleBrand> {
        at: Option<InsertPoint<'static, Dyn, B, llvmkit_ir::PositionedBefore>>,
        parameter: IntValueId<i32, B>,
        type_capability: Rc<RefCell<Option<TypeId>>>,
        block_capabilities: Rc<RefCell<Vec<TypeId>>>,
    }

    impl<B: ModuleBrand> FunctionPass<B> for TruncateParameter<B> {
        type Access = PatchBody;
        type Requires = ();
        const NAME: &'static str = "truncate-parameter";

        fn run<'m, 'ctx>(
            &mut self,
            cx: FnCx<'m, '_, 'ctx, B, PatchBody, ()>,
        ) -> IrResult<FnReport<B>>
        where
            'ctx: 'm,
            Self: 'ctx,
        {
            let mut patch = cx.mutate();
            // The body's blocks are `ReadOnly` too: the rung mutates through
            // `patch`, not through them.
            let body = patch.function_mut();
            let mut block_capabilities = vec![capability(
                body.entry_block()
                    .expect("coherent function body")
                    .expect("entry"),
            )];
            block_capabilities.extend(
                body.basic_blocks()
                    .expect("coherent function body")
                    .map(capability),
            );
            *self.block_capabilities.borrow_mut() = block_capabilities;
            let i8_ty = patch.module().i8_type();
            *self.type_capability.borrow_mut() = Some(capability(i8_ty));
            let at = self.at.take().expect("the pass runs once");
            patch
                .builder_at(at)?
                .trunc::<i32, i8, _, _>(self.parameter, i8_ty, "t")?;
            Ok(patch.done())
        }
    }

    let mut module = Module::dynamic("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type(i32_ty, [i32_ty.as_type()])?,
        Linkage::External,
    )?;
    let parameter: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let (_, ret) = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(entry)?
        .ret(parameter)?;
    let builder = IrBuilder::new_for::<Dyn>(&mut key)
        .position_before(ret.placed().expect("attached anchor"))?;
    // A type of another module is refused before anything is built.
    let other = Module::dynamic("other")?;
    let refused = builder.trunc::<i32, i8, _, _>(parameter, other.as_view().i8_type(), "u");
    assert!(matches!(refused, Err(IrError::ForeignType)), "{refused:?}");
    let at = builder.save_insert_point();
    let parameter = parameter.id();
    let verified = module.verify()?;

    let type_capability = Rc::new(RefCell::new(None));
    let block_capabilities = Rc::new(RefCell::new(Vec::new()));
    let mut analyses = Analyses::new();
    let patched = run_function_pass(
        TruncateParameter {
            at: Some(at),
            parameter,
            type_capability: type_capability.clone(),
            block_capabilities: block_capabilities.clone(),
        },
        verified,
        f,
        &mut analyses,
    )?;
    assert_eq!(*type_capability.borrow(), Some(TypeId::of::<ReadOnly>()));
    assert_eq!(
        *block_capabilities.borrow(),
        [TypeId::of::<ReadOnly>(); 2],
        "the entry block, then the one block of the walk"
    );
    let printed = patched.to_string();
    assert!(printed.contains("%t = trunc i32 %0 to i8"), "{printed}");

    // `Module::admit_type`: a type read through the view comes back at the
    // unverified module's `Mutable`; one of another module is refused, as the
    // builder refused it above.
    let read_only = patched.as_view().i8_type().as_type();
    let admitted = patched.admit_type(read_only)?;
    assert_eq!(capability(admitted), TypeId::of::<Mutable>());
    assert_eq!(admitted, patched.i8_type().as_type());
    let refused = patched.admit_type(other.as_view().i8_type().as_type());
    assert!(matches!(refused, Err(IrError::ForeignType)), "{refused:?}");
    Ok(())
}
