//! Compare the current direct call forms for the same typed callee.
//! Print and verify the IR only. The mismatched call must never be executed.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    CallingConv, IrBuilder, IrError, Linkage, ParameterAttributeFlag, TypedFunctionValue,
    module_new,
};

fn main() -> Result<(), IrError> {
    let mut module = module_new!("abi")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = key.types().typed_function_type_of::<fn(i8) -> i32>()?;
    let raw = key
        .globals()
        .function_builder::<i32, _>("lookup", ty)
        .linkage(Linkage::External)
        .calling_conv(CallingConv::FAST)
        .param_attribute(0, ParameterAttributeFlag::ZERO_EXT)
        .build()?;
    let lookup = TypedFunctionValue::<i32, (i8,), _>::try_from_function(m.resolve(raw)?)?.id();
    let caller = key
        .globals()
        .add_typed_function_of::<fn(i8) -> i32, _>("caller", Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let (x,) = m.resolve(caller)?.params();
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let first = b.call(lookup, (x,), "plain")?;
    let second = b.call_with_config(lookup, (x,), llvmkit_ir::CallSiteConfig::new("configured"))?;
    let value = b.int_add::<i32, _, _, _>(
        b.resolve(first)?.result(),
        b.resolve(second)?.result(),
        "result",
    )?;
    b.ret(value)?;
    println!("; case direct_call\n{m}");
    module.verify_borrowed()
}
