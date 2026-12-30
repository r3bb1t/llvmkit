#![forbid(unsafe_code)]
use switch_probe::*;
use std::collections::HashMap;
pub fn trial()->Result<()> {
    make_guard!(key);
    let (mut f,entry) = Function::new(key)?;
    let (selector,wide) = f.parameters();
    let (exit,exit_body) = f.append_block::<()>()?;
    let (join,body) = f.append_block::<(i64,)>()?;
    make_guard!(key2);
    let (mut g,entry2)=Function::new(key2)?;
    let (selector2,wide2)=g.parameters();
    let (join2,body2)=g.append_block::<(i64,)>()?;

    let _=entry.switch(&mut f,selector2,exit.incoming(()))?;
    Ok(())
}
