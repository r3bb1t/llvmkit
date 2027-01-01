//! No adapter. Two independent requests before a function has an entry block.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrResult, Linkage, Module, SsaBuilder, SsaState};

fn main() -> IrResult<()> {
    let mut m = Module::dynamic("claims")?;
    let mut key = m.layout_token();
    let module = key.module();
    let id = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
    let f = module.resolve(id)?.as_function();
    let mut one = SsaState::for_function(module, f)?;
    let mut other = SsaState::for_function(module, f)?;
    assert_ne!(one.id(), other.id());
    let mut a = SsaBuilder::for_function(&mut key, f, &mut one)?;
    let entry = a.create_block("entry")?;
    let mut b = SsaBuilder::for_function(&mut key, f, &mut other)?;
    let unfinished = b.create_block("unfinished")?;
    let mut a = SsaBuilder::for_function(&mut key, f, &mut one)?;
    a.switch_to_block(entry)?;
    a.ret(42i32)?;
    a.finish()?;
    let error = module
        .verify_borrowed()
        .expect_err("second block remains open");
    eprintln!("first finish succeeded, verifier refused: {error:?}");
    let mut b = SsaBuilder::for_function(&mut key, f, &mut other)?;
    b.switch_to_block(unfinished)?;
    b.ret(7i32)?;
    b.finish()?;
    module.verify_borrowed()?;
    println!("{m}");
    Ok(())
}
