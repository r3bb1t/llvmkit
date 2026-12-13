//! llvmkit-specific. ConstantInt::classof in llvm/include/llvm/IR/Constants.h
//! distinguishes a literal with APInt storage from a symbolic ConstantExpr.
//! The result of a delta constructor must keep that distinction in Rust.

use llvmkit_ir::{IrResult, Module};

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("delta").expect("create test module");
    let mut layout = module.layout_token();
    let base = layout.globals().add_global("base", 0_i8)?;
    let other = layout.globals().add_global("other", 0_i8)?;
    let delta = layout.globals().try_delta_from(base, other)?;
    let adjusted = layout.globals().try_delta_from_plus(base, other, 7)?;
    let _ = delta.words();
    let _ = adjusted.ap_int();
    Ok(())
}
