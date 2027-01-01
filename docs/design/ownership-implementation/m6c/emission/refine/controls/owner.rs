#![forbid(unsafe_code)]
use refine::*;
type Sum = fn(i64, i64) -> i64;
fn main() {
    let mut a = Storage::default();
    let mut cx = Context::try_current().unwrap();
    let block = a
        .module()
        .unwrap()
        .add_function::<Sum>("first")
        .unwrap()
        .entry(&mut cx);
    let x = block.params().0;
    #[cfg(reuse)]
    {
        let module = block.ret(x);
        module
            .add_function::<Sum>("next")
            .unwrap()
            .entry(&mut cx)
            .ret(x);
    }
    #[cfg(other_owner)]
    {
        let mut b = Storage::default();
        b.module()
            .unwrap()
            .add_function::<Sum>("next")
            .unwrap()
            .entry(&mut cx)
            .ret(x);
    }
    #[cfg(reacquire)]
    {
        let module = block.ret(x);
        drop(cx);
        let mut new = Context::try_current().unwrap();
        module
            .add_function::<Sum>("next")
            .unwrap()
            .entry(&mut new)
            .ret(x);
    }
    #[cfg(bad_scope)]
    {
        let module = block.ret(x);
        module
            .add_function::<Sum>("nested")
            .unwrap()
            .with_entry(|other| other.ret(x));
    }
    #[cfg(substitute)]
    {
        let mut b = Storage::default();
        block
            .ret(x)
            .add_function::<Sum>("nested")
            .unwrap()
            .with_entry(|_| b.module().unwrap());
    }
    #[cfg(after_ret)]
    {
        block.ret(x);
        block.ret(x);
    }
    #[cfg(worker)]
    std::thread::scope(|s| {
        s.spawn(move || x);
    });
    #[cfg(nested)]
    {
        let module = block.ret(x);
        Context::scope(|mut left| {
            Context::scope(|mut right| {
                let a = module.add_function::<Sum>("next").unwrap().entry(&mut left);
                let value = a.params().0;
                a.ret(value)
                    .add_function::<Sum>("third")
                    .unwrap()
                    .entry(&mut right)
                    .ret(value);
            })
        });
    }
    #[cfg(not(any(
        reuse,
        other_owner,
        reacquire,
        bad_scope,
        substitute,
        after_ret,
        worker,
        nested
    )))]
    {
        block.ret(x);
    }
}
