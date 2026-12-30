#![forbid(unsafe_code)]
use position_probe::*;
use std::collections::TryReserveError;
pub fn run() -> Result<(),TryReserveError> {
make_guard!(root);
let (mut f,mut entry)=Function::new(root)?;
let (mut a,al,ai)=f.block()?;
let (mut b,bl,bi)=f.block()?;
let mut prev=None;for slot in [&mut a,&mut b]{let mut q=slot.writer(&mut f);
if let Some(id)=prev{let _=q.available(id);}prev=Some(q.arg().id());}
Ok(())
}
