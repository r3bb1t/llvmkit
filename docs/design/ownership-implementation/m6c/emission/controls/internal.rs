#![forbid(unsafe_code)]
// Same visibility as the operation facade in the external example.
#[path="../lab/examples/typed/mod.rs"]
mod typed;
use typed::*;
use emission::make_guard;
fn main(){
    let mut body=Body::default();
    make_guard!(id);
    let mut entry=body.open(id).unwrap();
    let address=entry.offset();
    let value=entry.emit(Expression::Load(address));
    #[cfg(internal_role)]
    entry.emit(Expression::Add(address,value));
    #[cfg(internal_result)]
    let _:Address<'_>=entry.emit(Expression::Mul(value,value));
    #[cfg(internal_void)]
    let _:Word<'_>=entry.store(value,address);
    #[cfg(internal_raw)]
    let _=value.0;
    #[cfg(internal_forgery)]
    let _=Word(value.0, Default::default());
    #[cfg(internal_cross)]
    {
        let mut other=Body::default();
        make_guard!(second);
        let mut b=other.open(second).unwrap();
        b.emit(Expression::Load(address));
    }
    entry.ret(value);
}
