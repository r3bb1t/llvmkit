#![forbid(unsafe_code)]
use refine::*;
fn body<P, O>(mut block: Block<'_, P, O>) -> ModuleBuilder<'_, O> {
    let (x, y) = block.params();
    let z = block.int_add(x, y);
    block.ret(z)
}
fn main() -> Result<(), Busy> {
    let mut a = Storage::default();
    let mut m = a.module().unwrap();
    let mut cx = Context::try_current()?;
    assert!(matches!(Context::try_current(), Err(Busy)));
    for _ in 0..3 {
        m = body(m.open(&mut cx));
    }
    m = m.define(|block| body(block));
    Context::scope(|mut extra| {
        let mut b = Storage::default();
        let first = m.open(&mut cx);
        let other = b.module().unwrap().open(&mut extra);
        let x = first.params().0;
        let y = other.params().1;
        assert!(other.ret(y).ir().contains("ret i64 %y"));
        let done = first.ret(x);
        println!("; case independent\n{}", done.ir());
    });
    let mut interrupted = Storage::default();
    let pending = interrupted.module().unwrap().open(&mut cx);
    let _abandoned = std::mem::ManuallyDrop::new(pending);
    assert!(interrupted.module().is_err());
    drop(cx);
    let real = Context::try_current()?;
    std::mem::forget(real);
    assert!(matches!(Context::try_current(), Err(Busy)));
    Ok(())
}
