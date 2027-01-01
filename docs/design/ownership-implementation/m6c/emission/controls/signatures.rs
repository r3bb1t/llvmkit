#![forbid(unsafe_code)]
use emission::*;
fn main(){
    let mut storage=Storage::default();
    let m=storage.module().unwrap();
    let d=Declaration(1);
    #[cfg(void_value)]
    m.define(d.typed::<fn(i64)>(), |f|{
        let b=f.append_block();
        let (x,)=b.params();
        b.ret(x)
    });
    #[cfg(nonvoid)]
    m.define(d.typed::<fn(f64)->f64>(), |f|f.append_block().ret_void());
    #[cfg(wrong_double)]
    m.define(d.typed::<fn(f64)->f64>(), |f|{
        let b=f.append_block();
        let x=b.int_value(3);
        b.ret(x)
    });
    #[cfg(wrong_destructure)]
    m.define(d.typed::<fn(i64,i64)->i64>(),|f|{
        let b=f.append_block();
        let (x,)=b.params();
        b.ret(x)
    });
}
