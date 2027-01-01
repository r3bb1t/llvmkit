#![forbid(unsafe_code)]
use refine::*;
type Pair = fn(i64, i64) -> i64;
fn main() {
    let mut storage = Storage::default();
    let f = storage
        .module()
        .unwrap()
        .add_function::<Pair>("scoped")
        .unwrap();
    #[cfg(direct_question)]
    f.with_entry(|mut b| {
        let (x, _) = b.params();
        let _ = b.zext_to(x, 128)?;
        b.ret(x)
    });
    #[cfg(parent)]
    {
        let mut other = Storage::default();
        let _ = f.try_with_entry::<WidthError>(|_| Ok(other.module().unwrap()));
    }
    #[cfg(fail_escape)]
    {
        let _ = f.try_with_entry(|b| Err(b.params().0));
    }
    #[cfg(recover_stale)]
    {
        let mut cx = Context::try_current().unwrap();
        let b = f.entry(&mut cx);
        let x = b.params().0;
        let _saved = std::mem::ManuallyDrop::new(b);
        storage.resume::<Pair>().unwrap().entry(&mut cx).ret(x);
    }
    #[cfg(not(any(direct_question, parent, fail_escape, recover_stale)))]
    {
        let outcome = f.try_with_entry::<WidthError>(|mut b| {
            let (x, _) = b.params();
            let _ = b.zext_to(x, 128)?;
            Ok(b.ret(x))
        });
        assert!(outcome.is_ok());
    }
}
