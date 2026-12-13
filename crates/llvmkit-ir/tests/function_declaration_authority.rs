//! llvmkit-specific. LLVM has no typed parameter schema callbacks.
use llvmkit_ir::function_signature::token::ValidatedFunctionParams;
use llvmkit_ir::{
    Capability, FunctionParamList, FunctionValue, IrError, IrResult, Linkage, Module, ModuleBrand,
    ReadOnly, ReturnMarker, SignatureTypes, Type, Value,
};

struct Refusing<const N: u32>;

impl<const N: u32> FunctionParamList for Refusing<N> {
    const ARITY: u32 = N;
    type Values<'ctx, B: ModuleBrand + 'ctx, C: Capability> = ();

    fn ir_types<'ctx, B>(
        _module: &mut SignatureTypes<'_, 'ctx, B>,
    ) -> IrResult<Vec<Type<'ctx, B, ReadOnly>>>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(Vec::new())
    }

    fn validate<'ctx, R, B>(_function: FunctionValue<'ctx, R, B, ReadOnly>) -> IrResult<()>
    where
        R: ReturnMarker,
        B: ModuleBrand + 'ctx,
    {
        Err(IrError::InvalidOperation {
            message: "refused by custom schema",
        })
    }

    fn values<'ctx, R, B, C: Capability>(
        _validated: &ValidatedFunctionParams<Self, FunctionValue<'ctx, R, B, C>>,
    ) -> Self::Values<'ctx, B, C>
    where
        R: ReturnMarker,
        B: ModuleBrand + 'ctx,
    {
    }

    fn values_from_phi_values<'ctx, B, C: Capability>(
        _validated: &ValidatedFunctionParams<Self, &[Value<'ctx, B, C>]>,
    ) -> Self::Values<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
    }
}

/// llvmkit-specific admission at `llvm/lib/IR/Function.cpp::Function::Function`.
#[test]
fn typed_declaration_checks_arity_before_publication() -> IrResult<()> {
    for varargs in [false, true] {
        let mut module = Module::dynamic("arity")?;
        let err = if varargs {
            module
                .layout_token()
                .globals()
                .add_typed_varargs_function::<(), Refusing<1>, _>("f", Linkage::External)
                .err()
        } else {
            module
                .layout_token()
                .globals()
                .add_typed_function::<(), Refusing<1>, _>("f", Linkage::External)
                .err()
        };
        assert!(matches!(
            err,
            Some(IrError::FunctionParameterCountMismatch {
                expected: 1,
                got: 0
            })
        ));
        assert!(module.function_dyn("f").is_none());
        module
            .layout_token()
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        module.verify()?;
    }
    Ok(())
}

/// llvmkit-specific admission at `llvm/lib/IR/Function.cpp::Function::Function`.
#[test]
fn custom_validation_can_refuse_the_typed_facade_after_publication() -> IrResult<()> {
    let mut module = Module::dynamic("custom")?;
    let result = module
        .layout_token()
        .globals()
        .add_typed_function::<(), Refusing<0>, _>("f", Linkage::External);
    assert!(matches!(
        result,
        Err(IrError::InvalidOperation {
            message: "refused by custom schema"
        })
    ));
    assert!(module.function_dyn("f").is_some());
    module.verify()?;
    Ok(())
}

struct InconsistentReturn;

impl llvmkit_ir::FunctionReturn for InconsistentReturn {
    type Marker = i32;

    fn ir_type<'ctx, B: ModuleBrand + 'ctx>(
        module: &mut SignatureTypes<'_, 'ctx, B>,
    ) -> IrResult<Type<'ctx, B, ReadOnly>> {
        Ok(module.as_view().i64_type().as_type())
    }

    fn matches_ir_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(_ty: Type<'ctx, B, C>) -> bool {
        true
    }

    fn expected_kind_label() -> llvmkit_ir::TypeKindLabel {
        llvmkit_ir::TypeKindLabel::Integer
    }

    type CallResult<'ctx, B: ModuleBrand + 'ctx, C: Capability> = ();

    fn call_result_from_value<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        _validated: &llvmkit_ir::function_signature::token::ValidatedCallResult<
            Self,
            Value<'ctx, B, C>,
        >,
    ) -> Self::CallResult<'ctx, B, C> {
    }
}

/// llvmkit-specific admission at `llvm/lib/IR/Function.cpp::Function::Function`.
#[test]
fn return_schema_cannot_bypass_the_static_marker() {
    let mut module = Module::dynamic("return-type").expect("create test module");
    let result = module
        .layout_token()
        .globals()
        .add_typed_function::<InconsistentReturn, (), _>("f", Linkage::External);
    assert!(matches!(result, Err(IrError::ReturnTypeMismatch { .. })));
    assert!(module.function_dyn("f").is_none());
}

/// llvmkit-specific admission at `llvm/include/llvm/IR/IRBuilder.h::IRBuilderBase::CreateCall`.
#[test]
fn indirect_call_checks_the_marker_before_emission() -> IrResult<()> {
    let mut module = Module::dynamic("indirect")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (llvmkit_ir::Ptr,), _>("host", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let (ptr,) = ir.resolve(f)?.params();
    let builder = llvmkit_ir::IrBuilder::at_end(&mut key, entry)?;
    let result = builder.indirect_call::<fn() -> InconsistentReturn, _, _, _>(ptr, (), "result");
    assert!(matches!(result, Err(IrError::ReturnTypeMismatch { .. })));
    assert_eq!(ir.instruction_count()?, 0);
    builder.ret_void()?;
    module.verify()?;
    Ok(())
}
