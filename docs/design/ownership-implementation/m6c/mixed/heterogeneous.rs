//! Actual generic typed constructor, independent of the two-i32 mixed adapter.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrBuilder, IrResult, Linkage, Module};
fn main() -> IrResult<()> {
    let mut m = Module::dynamic("heterogeneous")?;
    let mut k = m.layout_token();
    let id = k
        .globals()
        .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
    let f = k.module().resolve(id)?;
    let (n,) = f.params();
    let entry = f.append_basic_block(&mut k, "entry")?;
    let (head, (x, _)) = IrBuilder::new_for::<i32>(&mut k)
        .append_block_typed::<(i32, i64), _, _>(f.as_function(), "head")?;
    let b = IrBuilder::at_end(&mut k, entry)?;
    b.br_call(head.call((n, 7i64)))?;
    IrBuilder::at_end(&mut k, head)?.ret(x)?;
    m.verify_borrowed()?;
    println!("{m}");
    Ok(())
}
