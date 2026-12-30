#![forbid(unsafe_code)]
use position_probe::*;
use std::collections::TryReserveError;
pub fn run() -> Result<(),TryReserveError> {
make_guard!(root);
let (mut f,mut entry)=Function::new(root)?;
let (mut a,al,ai)=f.block()?;
let (mut b,bl,bi)=f.block()?;
let mut w=a.writer(&mut f);
let x=w.arg();
let y=w.int_add(x,x)?;
let mut other=b.writer(&mut f);let id=y.id();let _=other.available(id);
Ok(())
}
