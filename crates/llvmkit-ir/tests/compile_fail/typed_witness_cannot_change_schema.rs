//! llvmkit-specific. A callback can read only the validated input under
//! its own schema. Neither changing the schema nor replacing the value works.
use llvmkit_ir::function_signature::token::{ValidatedCallResult, ValidatedFunctionParams};
use llvmkit_ir::{Argument, FunctionParam, FunctionReturn, ModuleBrand, Value};

struct Custom;

fn unrelated<'ctx, B: ModuleBrand>(
    value: Value<'ctx, B>,
    result: &ValidatedCallResult<Custom, Value<'ctx, B>>,
    param: &ValidatedFunctionParams<Custom, Argument<'ctx, B>>,
    phi: &ValidatedFunctionParams<Custom, Value<'ctx, B>>,
) {
    let _ = i32::call_result_from_value(result);
    let _ = i32::value_from_argument(param);
    let _ = i32::value_from_value(phi);
    let _ = ValidatedCallResult::<i32, _>::new(value);
    let _ = ValidatedFunctionParams::<i32, _>::new(value);
}

fn main() {}
