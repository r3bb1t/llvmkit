//! Independent caller of the existing builder. Run with check.py.
#![forbid(unsafe_code)]
use llvmkit_ir::{CallingConv, IrError, Linkage, ParameterAttributeFlag as Attr, module_new};
fn main() -> Result<(), IrError> {
    for case in [
        "pointer",
        "integer",
        "missing",
        "both",
        "common",
        "vararg",
        "appending",
    ] {
        let mut module = module_new!("cfg")?;
        let mut key = module.layout_token();
        let m = key.module();
        let ty = m.i32_type();
        let ptr = m.ptr_type(llvmkit_ir::AddressSpace::DEFAULT);
        let args = [ptr.as_type(), ty.as_type()];
        let sig = if case == "vararg" {
            m.variadic_function_type(ty, args)?
        } else {
            m.function_type(ty, args)?
        };
        let b = key.globals().function_builder::<i32, _>("lookup", sig);
        let result = match case {
            "pointer" => b.param_attribute(0, Attr::NO_ALIAS),
            "integer" => b.param_attribute(1, Attr::NO_ALIAS),
            "missing" => b.param_attribute(2, Attr::NO_ALIAS),
            "both" => b
                .param_attribute(1, Attr::ZERO_EXT)
                .param_attribute(1, Attr::SIGN_EXT),
            "common" => b.linkage(Linkage::Common),
            "appending" => b.linkage(Linkage::Appending),
            "vararg" => b.calling_conv(CallingConv::FAST),
            _ => unreachable!(),
        }
        .build();
        println!("; case {case}\n{m}");
        eprintln!(
            "{case} build={:?}, verify={:?}",
            result.map(|_| ()),
            module.verify_borrowed()
        );
    }
    Ok(())
}
