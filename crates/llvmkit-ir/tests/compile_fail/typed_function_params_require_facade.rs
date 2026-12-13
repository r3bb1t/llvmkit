//! llvmkit typestate compile-fail (Doctrine D4/D7).
//! Closest upstream: `FunctionTest.hasLazyArguments` for ordered arguments;
//! llvmkit keeps unchecked tuple extraction behind `TypedFunctionValue`.

use llvmkit_ir::{FunctionParam, FunctionParamList, Linkage, Module};

fn main() {
    let mut m = Module::dynamic("typed-params-require-facade").expect("create test module");
    let raw = m
        .resolve(
            m.layout_token()
                .globals()
                .add_typed_function::<i32, (f64,), _>("raw", Linkage::External)
                .unwrap(),
        )
        .expect("live ID")
        .as_function();
    let arg = raw.param(0).unwrap();
    let _value = <i32 as FunctionParam>::value_from_argument(arg);
    let _tuple = <(i32,) as FunctionParamList>::values(raw);
    Ok::<(), llvmkit_ir::IrError>(()).unwrap();
}
