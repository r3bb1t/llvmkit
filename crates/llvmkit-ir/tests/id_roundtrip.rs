//! Public-surface coverage for the 0.0.4 value-id family (cycle A):
//! `handle.id()` mints a storable, module-tagged id, and
//! [`Module::resolve`] / [`Module::try_view`] resolve it back into a borrowing
//! handle.
//!
//! llvmkit-specific: LLVM's C++ has no split between a borrowing handle and a
//! storable id — a `Value *` is both. These tests lock the round-trip
//! (`handle -> id -> handle`) for each id in the family, the `Copy + Send`
//! storability of the ids, and the runtime foreign-tag rejection — which needs
//! two modules sharing one brand *type* ([`llvmkit_ir::DynBrand`]), because
//! under two *distinct* brand types the mistake is a compile error and the
//! runtime check is unreachable.

use llvmkit_ir::{
    BasicBlockLabel, BlockId, Dyn, FloatValue, FloatValueId, FunctionId, GlobalAliasId, GlobalId,
    GlobalIfuncId, GlobalVariable, IntValue, IntValueId, IntoCallArg, IntoErasedValue,
    IntoFloatValue, IntoIntValue, IntoPointerValue, IrBuilder, IrError, Linkage, Module,
    ModuleBrand, ModuleRef, PointerValue, PointerValueId, TypedFunctionId, TypedVarArgsFunctionId,
    Unverified, Value, ValueId, module_new,
};

/// Round-trip: every typed handle mints an id whose `view` reproduces the
/// original handle. Covers an int value, a pointer value, a function, a
/// global, and a block label — plus the erased `Value`.
#[test]
fn handles_round_trip_through_to_id_and_view() -> Result<(), IrError> {
    let mut module = module_new!("id-round-trip")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;

    // Int value (a function argument narrowed to its static width).
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let a_id: IntValueId<i32, _> = a.id();
    assert_eq!(m.resolve(a_id)?, a, "IntValue did not survive id/view");

    // Pointer value (the second argument).
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(1)?.try_into()?;
    let p_id: PointerValueId<llvmkit_ir::SpaceDyn, _> = p.id();
    assert_eq!(m.resolve(p_id)?, p, "PointerValue did not survive id/view");

    // Function value.
    let f_id: FunctionId<Dyn, _> = m.resolve(f)?.id();
    assert_eq!(
        m.resolve(f_id)?,
        m.resolve(f)?,
        "FunctionValue did not survive id/view"
    );

    // Global variable.
    let g: GlobalVariable<'_, _> =
        m.resolve(key.globals().add_global("g", i32_ty.const_int(0_u32))?)?;
    let g_id: GlobalId<_> = g.id();
    assert_eq!(
        m.resolve(g_id)?,
        g,
        "GlobalVariable did not survive id/view"
    );

    // Block label (via both the storable id and the linear block).
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b_id: BlockId<Dyn, _> = entry.id();
    let label: BasicBlockLabel<Dyn, _> = m.resolve(b_id)?;
    assert_eq!(
        m.resolve(b_id)?,
        label,
        "BasicBlockLabel did not survive id/view"
    );
    assert_eq!(
        entry.id(),
        b_id,
        "linear BasicBlock::id disagreed with its label's id",
    );

    // Erased value id.
    let v: Value<'_, _> = a.as_erased();
    let v_id: ValueId<_> = v.id();
    assert_eq!(m.resolve(v_id)?, v, "erased Value did not survive id/view");

    Ok(())
}

/// `try_view` returns `Some` for an id that genuinely belongs to the module
/// (the tag-check-passes branch). The foreign-tag `None` branch is
/// [`try_view_returns_none_for_a_foreign_tag`].
#[test]
fn try_view_returns_some_for_owned_ids() -> Result<(), IrError> {
    let mut m_owner = module_new!("id-try-view")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = m_layout
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    assert_eq!(m.try_view(a.id()), Some(a));
    assert_eq!(m.try_view(m.resolve(f)?.id()), Some(m.resolve(f)?));

    // `view` and `try_view` agree on the resolvable case.
    assert_eq!(m.resolve(a.id())?, m.try_view(a.id()).expect("owned id"));
    Ok(())
}

/// `view`/`try_view` also work through a [`Verified`](llvmkit_ir::Verified)
/// module token, not just the unverified one — the API lives on
/// `Module<_, _, S>` for every state `S`.
#[test]
fn view_works_on_verified_module() -> Result<(), IrError> {
    let mut module = module_new!("id-verified-view")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let g: GlobalVariable<'_, _> =
        m.resolve(key.globals().add_global("g", i32_ty.const_int(7_u32))?)?;
    let g_id = g.id();

    let f = key
        .globals()
        .function_builder::<i32, _>("f", fn_ty)
        .build()?;
    let f_id: FunctionId<i32, _> = m.resolve(f)?.id();

    let verified = module.verify()?;
    // The id — not the handle — is what crosses the `verify` move: `g`
    // borrows the token `verify` consumed. Re-resolving `g_id` against the
    // verified token must land on the same global.
    assert_eq!(verified.resolve(g_id)?.id(), g_id);
    assert_eq!(
        verified.resolve(f_id)?,
        verified.resolve(f)?,
        "typed FunctionId<i32> round-trip"
    );
    Ok(())
}

/// The ids are `Copy` (a stored id can be re-viewed repeatedly) and `Send` —
/// the brand rides as the invariant phantom `fn(B) -> B`, which is `Send`
/// regardless of whether `B` itself is. This is a *compile-time* assertion,
/// instantiated below with a brand-generic helper so it holds for every brand.
#[test]
fn ids_are_copy_and_send() {
    fn assert_copy_send<T: Copy + Send>() {}

    fn id_bounds<'ctx, B: ModuleBrand + 'ctx>(_m: &'ctx Module<B, Unverified>) {
        assert_copy_send::<ValueId<B>>();
        assert_copy_send::<IntValueId<i32, B>>();
        assert_copy_send::<FloatValueId<f64, B>>();
        assert_copy_send::<PointerValueId<llvmkit_ir::SpaceDyn, B>>();
        assert_copy_send::<FunctionId<Dyn, B>>();
        assert_copy_send::<GlobalId<B>>();
        assert_copy_send::<BlockId<Dyn, B>>();
    }

    let m = module_new!("id-copy-send").expect("fresh module");
    id_bounds(&m);
}

/// `Debug` prints the tag and slot, never the phantom markers.
#[test]
fn id_debug_prints_tag_and_slot() -> Result<(), IrError> {
    let mut m_owner = module_new!("id-debug")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = m_layout
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rendered = format!("{:?}", a.id());
    assert!(rendered.contains("IntValueId"), "{rendered}");
    assert!(rendered.contains("tag"), "{rendered}");
    assert!(rendered.contains("slot"), "{rendered}");
    Ok(())
}

/// The foreign-tag rejection path of `try_view`: an id minted in module A,
/// resolved against module B, whose different
/// [`ModuleId`](llvmkit_ir::ModuleId) makes the tag check fail.
///
/// Two [`module_new!`](llvmkit_ir::module_new) modules cannot express this —
/// their distinct generated brand types make the cross-module call a *compile*
/// error, so it never reaches the runtime comparison. Two
/// [`llvmkit_ir::DynBrand`] modules share one brand type by design, which is
/// exactly what leaves the runtime tag as the only line of defence, so this is
/// where that line gets tested.
#[test]
fn try_view_returns_none_for_a_foreign_tag() -> Result<(), IrError> {
    let mut a_owner = Module::dynamic("tag-a")?;
    let mut a_layout = a_owner.layout_token();
    let a = a_layout.module();
    let b = Module::dynamic("tag-b")?;
    assert_ne!(a.id(), b.id());

    let i32_ty = a.i32_type();
    let fn_ty = a.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = a_layout
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let x: IntValue<'_, i32, _> = a.resolve(f)?.param(0)?.try_into()?;
    let x_id: IntValueId<i32, _> = x.id();

    // Compiles — same brand type on both sides — and is refused anyway.
    assert_eq!(b.try_view(x_id), None, "a foreign tag must not resolve");
    assert_eq!(
        a.try_view(x_id),
        Some(x),
        "the owning module still resolves"
    );
    Ok(())
}

/// llvmkit-specific. Owner admission gives the same refusal through the
/// module, a pass-style read view and an unpositioned builder.
#[test]
fn foreign_id_refusal_keeps_its_reason() -> Result<(), IrError> {
    let mut source_owner = Module::dynamic("source")?;
    let mut source_layout = source_owner.layout_token();
    let source = source_layout.module();
    let mut other = Module::dynamic("other")?;
    let integer = source.i32_type();
    let signature = source.function_type(integer, [integer.as_type()])?;
    let function = source_layout
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let argument: IntValue<'_, i32, _> = source.resolve(function)?.param(0)?.try_into()?;
    let id = argument.id();
    assert!(matches!(other.resolve(id), Err(IrError::ForeignValueId)));
    assert!(matches!(
        other.as_view().resolve(id),
        Err(IrError::ForeignValueId)
    ));
    let mut layout = other.layout_token();
    let builder = IrBuilder::new_for::<Dyn>(&mut layout);
    assert!(matches!(builder.resolve(id), Err(IrError::ForeignValueId)));
    Ok(())
}

/// B1a: [`IrBuilder::resolve`] / [`IrBuilder::try_view`] are the builder-side
/// twins of the module pair — at a build site the `Module` token is often not
/// in scope but the builder always is, so `b.resolve(id)?` is the canonical read.
/// Both must agree with `Module::resolve` / `Module::try_view` for the same id,
/// and both must work on an *unpositioned* builder (the methods live on the
/// state-generic impl block).
#[test]
fn builder_view_agrees_with_module_view() -> Result<(), IrError> {
    let mut module = module_new!("builder-view")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;

    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(1)?.try_into()?;
    let v: Value<'_, _> = a.as_erased();

    let b = IrBuilder::new(&mut key);

    assert_eq!(
        b.resolve(a.id())?,
        m.resolve(a.id())?,
        "builder view != module view"
    );
    assert_eq!(
        b.resolve(p.id())?,
        p,
        "PointerValueId did not survive b.view"
    );
    assert_eq!(
        b.resolve(v.id())?,
        v,
        "erased ValueId did not survive b.view"
    );
    assert_eq!(
        b.resolve(b.resolve(f)?.id())?,
        b.resolve(f)?,
        "FunctionId did not survive b.view"
    );

    assert_eq!(
        b.try_view(a.id()),
        Some(a),
        "try_view rejected an id minted in this builder's module",
    );

    Ok(())
}

/// A4: each *typed-value* id lifts back into its handle at a builder operand
/// position via the fallible `Into*Value` conversions, reproducing the handle
/// its `id` was minted from. This is the id analogue of the identity
/// operand lifts (`IntValue: IntoIntValue`), exercised directly here because
/// the builders do not accept ids until cycle B.
#[test]
fn typed_ids_lift_at_operand_positions() -> Result<(), IrError> {
    let mut m_owner = module_new!("id-operand")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(
        i32_ty,
        [i32_ty.as_type(), f32_ty.as_type(), ptr_ty.as_type()],
    )?;
    let f = m_layout
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;

    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let x: FloatValue<'_, f32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(2)?.try_into()?;

    // A reference reached through the module's read view is `ReadOnly`, and
    // a lift comes back at its reference's capability, so each lifted handle
    // is compared with the original at `ReadOnly`, where equality is defined:
    // the same slot of the same module, of the same type.
    let mref = ModuleRef::from(m.as_view());

    // Owned id + owning module -> Ok(original handle).
    assert_eq!(
        a.id().into_int_value(mref)?.as_erased(),
        a.as_erased().read_only(),
        "IntValueId did not lift back to its IntValue operand",
    );
    assert_eq!(
        x.id().into_float_value(mref)?.as_erased(),
        x.as_erased().read_only(),
        "FloatValueId did not lift back to its FloatValue operand",
    );
    assert_eq!(
        p.id().into_pointer_value(mref)?.as_erased(),
        p.as_erased().read_only(),
        "PointerValueId did not lift back to its PointerValue operand",
    );

    Ok(())
}

/// A4: the typed ids satisfy `IntoCallArg` for free through its blanket impls
/// over `IntoIntValue` / `IntoFloatValue` / `IntoPointerValue` — no dedicated
/// impl was written. A *compile-time* witness: if the bound did not hold this
/// test would not build.
#[test]
fn typed_ids_are_call_args() -> Result<(), IrError> {
    fn assert_int_call_arg<'ctx, B>(_: &IntValueId<i32, B>)
    where
        B: ModuleBrand + 'ctx,
        IntValueId<i32, B>: IntoCallArg<'ctx, i32, B>,
    {
    }
    fn assert_float_call_arg<'ctx, B>(_: &FloatValueId<f32, B>)
    where
        B: ModuleBrand + 'ctx,
        FloatValueId<f32, B>: IntoCallArg<'ctx, f32, B>,
    {
    }
    fn assert_ptr_call_arg<'ctx, B>(_: &PointerValueId<llvmkit_ir::Space<0>, B>)
    where
        B: ModuleBrand + 'ctx,
        PointerValueId<llvmkit_ir::Space<0>, B>: IntoCallArg<'ctx, llvmkit_ir::Ptr, B>,
    {
    }

    let mut m_owner = module_new!("id-call-arg")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m
        .function_type(
            i32_ty,
            [i32_ty.as_type(), f32_ty.as_type(), ptr_ty.as_type()],
        )
        .expect("valid function type");
    let f = m_layout
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let x: FloatValue<'_, f32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let p: PointerValue<'_, llvmkit_ir::Space<0>, _> = m.resolve(f)?.param(2)?.try_into()?;
    assert_int_call_arg(&a.id());
    assert_float_call_arg(&x.id());
    assert_ptr_call_arg(&p.id());
    Ok(())
}

/// A4: the foreign-tag rejection branch of the operand lifts — an id minted in
/// module A, lifted at an operand slot of module B, is
/// [`IrError::ForeignValueId`].
///
/// Same setup as [`try_view_returns_none_for_a_foreign_tag`], and same reason
/// it needs [`llvmkit_ir::DynBrand`]: under lifetime brands the mistake is a
/// compile error and the runtime check is unreachable.
#[test]
fn operand_lifts_reject_a_foreign_tag() -> Result<(), IrError> {
    let mut a_owner = Module::dynamic("operand-a")?;
    let mut a_layout = a_owner.layout_token();
    let a = a_layout.module();
    let mut b_module = Module::dynamic("operand-b")?;
    let mut b_key = b_module.layout_token();
    let b = b_key.module();

    // An `i32` value that belongs to module A.
    let a_i32 = a.i32_type();
    let a_fn_ty = a.function_type(a_i32, [a_i32.as_type()])?;
    let a_f = a_layout
        .globals()
        .add_function_dyn("f", a_fn_ty, Linkage::External)?;
    let a_param: IntValue<'_, i32, _> = a.resolve(a_f)?.param(0)?.try_into()?;
    let foreign: IntValueId<i32, _> = a_param.id();

    // A build site inside module B.
    let b_i32 = b.i32_type();
    let b_fn_ty = b.function_type(b_i32, [b_i32.as_type()])?;
    let b_f = b_key
        .globals()
        .add_function_dyn("f", b_fn_ty, Linkage::External)?;
    let b_entry = b.resolve(b_f)?.append_basic_block(&mut b_key, "entry")?;
    let builder = IrBuilder::new_for::<Dyn>(&mut b_key).try_position_at_end(b_entry)?;

    let err = builder
        .int_add(foreign, 1_i32, "bad")
        .expect_err("an operand from another module must not lift");
    assert!(matches!(err, IrError::ForeignValueId), "got {err:?}");

    // The same slot accepts B's own id, so the rejection is about the tag and
    // nothing else.
    let b_param: IntValue<'_, i32, _> = b.resolve(b_f)?.param(0)?.try_into()?;
    builder.int_add(b_param.id(), 1_i32, "good")?;
    Ok(())
}

// --------------------------------------------------------------------------
// B1-ops: `IntoErasedValue` — every id at an erased-by-design operand slot
// --------------------------------------------------------------------------

/// B1-ops: every id in the family — including the *erased* [`ValueId`] —
/// satisfies [`IntoErasedValue`], the bound carried by operand slots whose
/// declared parameter type is the erased `Value`. A *compile-time* witness:
/// if any bound did not hold this test would not build.
///
/// The erased `ValueId` is admitted here and nowhere else. These slots are
/// erased *by design*, so erased-in / erased-out is not the silent
/// erased -> typed narrowing that `IntoIntValue` & co. forbid — a doctrine the
/// compile-fail fixture `erased_id_not_int_operand.rs` still locks.
#[test]
fn every_id_is_an_erased_operand() {
    fn assert_erased_operand<'ctx, B, I>(_: &I)
    where
        B: ModuleBrand + 'ctx,
        I: IntoErasedValue<'ctx, B>,
    {
    }

    let mut module = module_new!("id-erased-operand").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m
        .function_type(
            i32_ty,
            [i32_ty.as_type(), f32_ty.as_type(), ptr_ty.as_type()],
        )
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)
        .unwrap();
    let g: GlobalVariable<'_, _> = m
        .resolve(
            key.globals()
                .add_global("g", i32_ty.const_int(0_u32))
                .unwrap(),
        )
        .expect("live ID");

    let a: IntValue<'_, i32, _> = m
        .resolve(f)
        .expect("live ID")
        .param(0)
        .unwrap()
        .try_into()
        .unwrap();
    let x: FloatValue<'_, f32, _> = m
        .resolve(f)
        .expect("live ID")
        .param(1)
        .unwrap()
        .try_into()
        .unwrap();
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m
        .resolve(f)
        .expect("live ID")
        .param(2)
        .unwrap()
        .try_into()
        .unwrap();

    assert_erased_operand(&a.as_erased().id());
    assert_erased_operand(&a.id());
    assert_erased_operand(&x.id());
    assert_erased_operand(&p.id());
    assert_erased_operand(&m.resolve(f).expect("live ID").id());
    assert_erased_operand(&g.id());

    // B1e: the alias / ifunc ids join the family — both handles are
    // `IsValue`s, so both widen at an erased-by-design operand slot.
    let alias = key
        .globals()
        .alias_builder("alias", i32_ty.as_type(), g)
        .build()
        .unwrap();
    let ifunc = key
        .globals()
        .ifunc_builder("ifunc", i32_ty.as_type(), g)
        .build()
        .unwrap();
    assert_erased_operand(&alias);
    assert_erased_operand(&ifunc);
}

/// B1-ops: a stored id drives an erased operand slot end-to-end, with no
/// intervening `view`. The typed id goes in at `store`'s value operand
/// and the erased id at `freeze`'s — both slots that took only a
/// borrowing handle before this slice — and the emitted IR is exactly what the
/// handle spelling produces.
#[test]
fn ids_drive_erased_operand_slots_without_a_view() -> Result<(), IrError> {
    let mut module = module_new!("id-erased-store")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type().as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("inc", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;

    let v = b.int_load::<i32, _, _>(p, "v")?;
    // `int_add` already hands back a storable id (cycle B1a).
    let n: IntValueId<i32, _> = b.int_add(v, 1_i32, "n")?;

    // Typed id straight into the erased *stored value* operand.
    b.store(n, p)?;
    // Erased id straight into `freeze`'s erased operand.
    let erased: ValueId<_> = b.resolve(n)?.as_erased().id();
    b.freeze(erased, "fr")?;
    b.ret_void()?;

    let text = format!("{m}");
    assert!(
        text.contains("store i32 %n, ptr %0, align 4\n"),
        "typed id did not reach the store operand; got:\n{text}"
    );
    assert!(
        text.contains("%fr = freeze i32 %n\n"),
        "erased id did not reach the freeze operand; got:\n{text}"
    );
    Ok(())
}

/// B1e: the module-level *declaration* family hands back its id directly, so
/// the round-trip witnessed here is the mirror of
/// [`handles_round_trip_through_to_id_and_view`] — `id -> view -> id` — across
/// the four ids this slice introduced plus the two it reuses. Also locks
/// [`TypedFunctionId::as_function`]'s pure retag against the facade's own
/// `as_function`: both must name the same function.
#[test]
fn declaration_ids_round_trip_through_view_and_id() -> Result<(), IrError> {
    let mut module = module_new!("id-declarations")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;

    // Erased function declaration, and the chainable builder's tail.
    let raw: FunctionId<Dyn, _> =
        key.globals()
            .add_function_dyn("raw", fn_ty, Linkage::External)?;
    assert_eq!(
        m.resolve(raw)?.id(),
        raw,
        "FunctionId did not survive view/id"
    );
    let built: FunctionId<i32, _> = key
        .globals()
        .function_builder::<i32, _>("built", fn_ty)
        .build()?;
    assert_eq!(
        m.resolve(built)?.id(),
        built,
        "FunctionBuilder::build's id did not survive view/id"
    );

    // Typed facade: the full `(Ret, Params)` schema rides on the id.
    let add: TypedFunctionId<i32, (i32, i32), _> = key
        .globals()
        .add_typed_function::<i32, (i32, i32), _>("add", Linkage::External)?;
    assert_eq!(
        m.resolve(add)?.id(),
        add,
        "TypedFunctionId did not survive view/id"
    );
    assert_eq!(
        m.resolve(add.as_function())?,
        m.resolve(add)?.as_function(),
        "TypedFunctionId::as_function disagreed with the facade's as_function"
    );

    // Variadic twin.
    let va: TypedVarArgsFunctionId<i32, (i32,), _> = key
        .globals()
        .add_typed_varargs_function::<i32, (i32,), _>("va", Linkage::External)?;
    assert_eq!(
        m.resolve(va)?.id(),
        va,
        "TypedVarArgsFunctionId did not survive view/id"
    );

    // Global variable, alias and ifunc.
    let g: GlobalId<_> = key.globals().add_global("g", i32_ty.const_int(0_u32))?;
    assert_eq!(m.resolve(g)?.id(), g, "GlobalId did not survive view/id");

    let alias: GlobalAliasId<_> = key
        .globals()
        .alias_builder("alias", i32_ty.as_type(), m.resolve(g)?)
        .build()?;
    assert_eq!(
        m.resolve(alias)?.id(),
        alias,
        "GlobalAliasId did not survive view/id"
    );

    let ifunc: GlobalIfuncId<_> = key
        .globals()
        .ifunc_builder("ifunc", i32_ty.as_type(), m.resolve(g)?)
        .build()?;
    assert_eq!(
        m.resolve(ifunc)?.id(),
        ifunc,
        "GlobalIfuncId did not survive view/id"
    );

    Ok(())
}
