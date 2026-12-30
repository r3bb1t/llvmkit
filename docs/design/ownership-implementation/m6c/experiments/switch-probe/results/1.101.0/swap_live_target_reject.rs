#![forbid(unsafe_code)]
use switch_probe::*;
use std::collections::HashMap;
pub fn trial()->Result<()> {
    make_guard!(key);
    let (mut f,entry) = Function::new(key)?;
    let (selector,wide) = f.parameters();
    let (exit,exit_body) = f.append_block::<()>()?;
    let (join,body) = f.append_block::<(i64,)>()?;
    let mut sw = entry.switch(&mut f,selector,exit.incoming(()))?;
    let mut join=join;let (mut alt,_)=f.append_block::<(i64,)>()?;let to=join.incoming((wide,));
    std::mem::swap(&mut join,&mut alt);sw.add_case(&mut f,0_i32,to)?;
    Ok(())
}
