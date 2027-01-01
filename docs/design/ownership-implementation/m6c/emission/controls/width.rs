#![forbid(unsafe_code)]
use emission::*;
fn main(){
    let mut store=Storage::default();
    make_guard!(root);
    let mut e=store.module().unwrap().add_function(Declaration(0),root).append_block();
    let (x,y,_)=e.params();
    let a=e.zext_to(x,137).unwrap();
    let b=e.zext_to(y,137).unwrap();
    #[cfg(unmatched)]
    e.int_add(a,b);
    #[cfg(independent)]
    {
        make_guard!(one);
        let (p,_)=e.match_width(a,b,one).unwrap();
        make_guard!(two);
        let (_,q)=e.match_width(a,b,two).unwrap();
        e.int_add(p,q);
    }
    #[cfg(escape_width)]
    {
        let mut saved=None;
        e.with_same_width(a,b,|_,v,_|saved=Some(v)).unwrap();
        let _=saved;
    }
    e.ret(x);
}
