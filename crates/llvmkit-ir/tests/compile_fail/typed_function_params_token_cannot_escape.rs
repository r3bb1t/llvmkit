//! llvmkit typestate compile-fail (Doctrine D4/D7).
//! Closest upstream: `FunctionTest.hasLazyArguments` for ordered arguments;
//! llvmkit keeps the validated-params capability scoped to one facade call.

use llvmkit_ir::function_signature::token::ValidatedFunctionParams;
use llvmkit_ir::{
    Argument, Capability, FunctionParam, IrResult, ModuleBrand, ReadOnly, SignatureTypes, Type,
    Value,
};

struct Leaker;

impl FunctionParam for Leaker {
    type Value<'ctx, B: ModuleBrand + 'ctx, C: Capability> = ();

    fn ir_type<'ctx, B>(module: &mut SignatureTypes<'ctx, B>) -> IrResult<Type<'ctx, B, ReadOnly>>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(module.as_view().i32_type().as_type())
    }

    fn validate_argument<'ctx, B>(_arg: Argument<'ctx, B, ReadOnly>) -> IrResult<()>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(())
    }

    fn value_from_argument<'ctx, B, C: Capability>(
        validated: &ValidatedFunctionParams<Self, Argument<'ctx, B, C>>,
    ) -> Self::Value<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        let _leaked: &'static _ = validated;
    }

    fn value_from_value<'ctx, B, C: Capability>(
        validated: &ValidatedFunctionParams<Self, Value<'ctx, B, C>>,
    ) -> Self::Value<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        let _leaked: &'static _ = validated;
    }
}

fn main() {}
