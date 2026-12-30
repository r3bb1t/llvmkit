#![forbid(unsafe_code)]
use owner_probe::*;
pub fn make<'f>(guard:Guard<'f>)->Result<(Function<'f,i64>,Open<'f>),std::collections::TryReserveError>{
    Function::new(guard)
}
pub fn check()->Result<(),std::collections::TryReserveError>{
make_guard!(k); let (mut f,mut a)=make(k)?; let x=f.arg();
let (_later, _target, only_in_later) = f.block::<i64>()?;
a.writer(&mut f).int_add(only_in_later, x)?;

Ok(())
}
