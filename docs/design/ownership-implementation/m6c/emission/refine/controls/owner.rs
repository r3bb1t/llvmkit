#![forbid(unsafe_code)]
use refine::*;
fn main() {
    let mut a = Storage::default();
    let mut cx = Context::try_current().unwrap();
    let block = a.module().unwrap().open(&mut cx);
    let x = block.params().0;
    #[cfg(reuse)]
    {
        let module = block.ret(x);
        module.open(&mut cx).ret(x);
    }
    #[cfg(other_owner)]
    {
        let mut b = Storage::default();
        b.module().unwrap().open(&mut cx).ret(x);
    }
    #[cfg(reacquire)]
    {
        let module = block.ret(x);
        drop(cx);
        let mut new = Context::try_current().unwrap();
        module.open(&mut new).ret(x);
    }
    #[cfg(bad_scope)]
    {
        let module = block.ret(x);
        module.define(|other| other.ret(x));
    }
    #[cfg(substitute)]
    {
        let mut b = Storage::default();
        block.ret(x).define(|_| b.module().unwrap());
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
                let a = module.open(&mut left);
                let value = a.params().0;
                a.ret(value).open(&mut right).ret(value);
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
