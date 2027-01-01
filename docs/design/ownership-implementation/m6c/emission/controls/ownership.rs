#![forbid(unsafe_code)]
use emission::*;
fn main() {
    let mut storage = Storage::default();
    let m = storage.module().unwrap();
    let d = Declaration(1);
    make_guard!(id);
    let f = m.add_function(d,id);
    #[cfg(arm)]
    {
        make_guard!(yes);
        make_guard!(no);
        let cond = f.condition();
        let a = f.cond_br(cond,yes,no);
        let x = a.params().0;
        let b = a.ret(x);
        b.ret(x);
    }
    #[cfg(not(arm))]
    {
        let entry = f.append_block();
        let (x,_,c) = entry.params();
        #[cfg(wrong_return)]
        entry.ret(c);
        let parent = entry.ret(x);
        #[cfg(after)]
        entry.ret(x);
        #[cfg(stale)]
        {
            make_guard!(new);
            parent.add_function(d,new).append_block().ret(x);
        }
        #[cfg(foreign)]
        {
            let mut other = Storage::default();
            make_guard!(new);
            other.module().unwrap().add_function(d,new).append_block().ret(x);
        }
        #[cfg(substitute)]
        {
            let mut other=Storage::default();
            parent.define(d,|_f|other.module().unwrap());
        }
        #[cfg(abandon)]
        parent.define(d,|f|std::mem::forget(f));
    }
}
