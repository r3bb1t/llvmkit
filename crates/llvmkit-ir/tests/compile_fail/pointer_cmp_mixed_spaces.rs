//! llvmkit-specific compile-fail (D3, D4): a pointer comparison takes one
//! address space for both operands, so a pointer in address space 0 and one in
//! address space 1 cannot be compared — a type error rather than the
//! verifier's run-time refusal.

use llvmkit_ir::{IntPredicate, IrBuilder, IrError, Linkage, NoFolder, Ptr, module_new};

fn main() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function_of::<fn(Ptr, Ptr<1>), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (p, q) = m.resolve(f)?.params();
    let _ = b.pointer_cmp(IntPredicate::Eq, p, q, "eq");
    Ok(())
}
