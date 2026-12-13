//! llvmkit-specific. LLVM has no exclusive signature writer.
//! A shared module cannot declare an identified type through a schema callback.
use llvmkit_ir::{FunctionParam, FunctionParamList, FunctionReturn, IrStruct, Module};
#[derive(IrStruct)]
struct Item {
    count: i32,
}
fn main() {
    let owner = Module::dynamic("module").expect("create test module");
    let _ = <Item as FunctionReturn>::ir_type((&owner).into());
    let _ = <Item as FunctionParam>::ir_type((&owner).into());
    let _ = <(Item,) as FunctionParamList>::ir_types((&owner).into());
}
