#![forbid(unsafe_code)]
use owner_probe::*;
pub fn make<'f>(guard:Guard<'f>)->Result<(Function<'f,i64>,Open<'f>),std::collections::TryReserveError>{
    Function::new(guard)
}

pub fn unbounded<'x>() -> Result<(Function<'x,i64>,Open<'x>),std::collections::TryReserveError>{
    make_guard!(local);make(local)
}
