#![forbid(unsafe_code)]
use emission::*;
fn main(){
    let mut s=FunctionStorage::default();
    make_guard!(owner);
    let mut f=s.open(owner);
    let left=f.arm(Arm::Left);
    let join=f.join();
    let first=f.entry();
    let callee=f.binary();
    let tail=f.next_function();
    let _=(join,callee,tail);
    make_guard!(id);
    let mut b=f.block(first,id).unwrap();
    let (x,y,c)=b.params();
    let _=(x,y,c);
    #[cfg(bad_argument)]
    b.call(callee,(x,c));
    #[cfg(arity)]
    b.call(callee,(x,));
    #[cfg(after_tail)]
    {b.musttail_ret(tail,(x,y,c));b.ret(x);}
    #[cfg(wrong_signature)]
    b.musttail_ret(callee,(x,y,c));
    #[cfg(wrong_role)]
    b.cond_br(c,left,join);
    #[cfg(no_input)]
    b.parameter();
    #[cfg(foreign_label)]
    {
        let mut other=FunctionStorage::default();
        make_guard!(foreign);
        let other_flow=other.open(foreign);
        b.cond_br(c,left,other_flow.arm(Arm::Left));
    }
    #[cfg(bad_edge)]
    {
        b.cond_br(c,left,left);
        make_guard!(next);
        let arm=f.block(left,next).unwrap();
        let condition=arm.params().2;
        arm.br(join,condition);
    }
}
