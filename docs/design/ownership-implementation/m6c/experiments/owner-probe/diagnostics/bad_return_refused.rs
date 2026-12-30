#![forbid(unsafe_code)]
use owner_probe::*;
pub fn make<'f>(guard:Guard<'f>)->Result<(Function<'f,i64>,Open<'f>),std::collections::TryReserveError>{
    Function::new(guard)
}
pub fn check()->Result<(),std::collections::TryReserveError>{
make_guard!(first); make_guard!(second);
let (mut f,mut a)=make(first)?;
let (mut g,mut b)=make(second)?;
let x=f.arg();let y=g.arg();
let z=f.constant32(12)?;let _=a.returning(&mut f).value(z);
Ok(())
}
