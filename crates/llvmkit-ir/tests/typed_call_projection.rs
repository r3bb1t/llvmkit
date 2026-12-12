//! llvmkit-specific. A custom lift can return an unrelated value even
//! when the Rust tuple has the declared schema.
use llvmkit_ir::{
    CheckedCallArg, IntoCallArg, IrBuilder, IrError, IrResult, Linkage, Module, ModuleBrand, Value,
};

struct Lift<'ctx, B: ModuleBrand>(Value<'ctx, B>);

impl<'ctx, B: ModuleBrand + 'ctx> IntoCallArg<'ctx, i32, B> for Lift<'ctx, B> {
    type Operand = CheckedCallArg<'ctx, B>;

    fn into_call_operand(self) -> Self::Operand {
        CheckedCallArg(self.0)
    }
}

/// llvmkit-specific admission at `llvm/lib/IR/Instructions.cpp::CallInst::init`.
#[test]
fn typed_call_checks_open_lifts_against_the_callee() -> IrResult<()> {
    let foreign = Module::dynamic("foreign");
    let mut module = Module::dynamic("open");
    let mut key = module.layout_token();
    let ir = key.module();
    let caller = key
        .globals()
        .add_typed_function::<(), (), _>("caller", Linkage::External)?;
    let callee = key
        .globals()
        .add_typed_function::<(), (i32,), _>("callee", Linkage::External)?;
    let variadic = key
        .globals()
        .add_typed_varargs_function::<(), (i32,), _>("variadic", Linkage::External)?;
    let entry = ir.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::at_end(&mut key, entry)?;
    let i32_v = ir.i32_type().const_int(42_i32).as_erased();
    let foreign_v = foreign.i32_type().const_int(42_i32).as_erased();
    let i64_v = ir.i64_type().const_int(42_i64).as_erased();

    assert!(matches!(
        b.call(callee, (Lift(foreign_v),), ""),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        b.typed_call_builder(callee, (Lift(i64_v),)).build(),
        Err(IrError::CallArgumentTypeMismatch { index: 0, .. })
    ));
    assert!(matches!(
        b.call_with_config(callee, (Lift(i64_v),), llvmkit_ir::CallSiteConfig::new("")),
        Err(IrError::CallArgumentTypeMismatch { index: 0, .. })
    ));
    assert!(matches!(
        b.varargs_call(variadic, (Lift(i64_v),), Vec::<Value<'_, _>>::new(), ""),
        Err(IrError::CallArgumentTypeMismatch { index: 0, .. })
    ));
    assert_eq!(ir.instruction_count(), 0);
    b.call(callee, (Lift(i32_v),), "")?;
    b.ret_void()?;
    module.verify()?;
    Ok(())
}

/// llvmkit-specific. LLVM CallBase keeps the spelled function type independent
/// of the declaration. Typed results still have to match the exposed marker.
#[test]
fn explicit_call_site_type_respects_retained_evidence() -> IrResult<()> {
    use llvmkit_ir::CallSiteConfig;
    let other = Module::dynamic("other");
    let foreign = other.function_type_no_parameters(other.i32_type())?;
    let mut module = Module::dynamic("override");
    let mut key = module.layout_token();
    let ir = key.module();
    let caller = key
        .globals()
        .add_typed_function::<(), (), _>("caller", Linkage::External)?;
    let callee = key
        .globals()
        .add_typed_function::<i32, (), _>("callee", Linkage::External)?;
    let caller = ir.resolve(caller)?;
    let callee = ir.resolve(callee)?;
    let mismatch = ir.function_type_no_parameters(ir.i64_type())?;
    let config = || CallSiteConfig::new("x").call_site_type(mismatch);
    let entry = caller.append_basic_block(&mut key, "entry")?;
    let normal = caller.append_basic_block(&mut key, "normal")?;
    let unwind = caller.append_basic_block(&mut key, "unwind")?;
    let mismatch_block = caller.append_basic_block(&mut key, "mismatch")?;
    let erased_block = caller.append_basic_block(&mut key, "erased")?;
    let b = IrBuilder::at_end(&mut key, entry)?;
    assert!(matches!(
        b.call_with_config(callee, (), CallSiteConfig::new("").call_site_type(foreign)),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        b.call_with_config(callee, (), config()),
        Err(IrError::TypeIdentityMismatch { .. })
    ));
    assert!(matches!(
        b.invoke_with_config(callee, (), &normal, &unwind, config()),
        Err(IrError::TypeIdentityMismatch { .. })
    ));
    let b = IrBuilder::at_end(&mut key, mismatch_block)?;
    assert!(matches!(
        b.invoke_dyn_with_config(
            callee.as_function(),
            Vec::<Value<'_, _>>::new(),
            &normal,
            &unwind,
            config()
        ),
        Err(IrError::ReturnTypeMismatch { .. })
    ));
    assert_eq!(ir.instruction_count(), 0);
    IrBuilder::at_end(&mut key, erased_block)?.invoke_dyn_with_config(
        callee.as_function().as_dyn(),
        Vec::<Value<'_, _>>::new(),
        &normal,
        &unwind,
        config(),
    )?;
    assert_eq!(ir.instruction_count(), 1);
    assert!(ir.to_string().contains("invoke i64 @callee("));
    Ok(())
}
