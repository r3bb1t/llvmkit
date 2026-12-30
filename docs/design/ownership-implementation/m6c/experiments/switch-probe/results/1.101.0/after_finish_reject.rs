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

    sw.finish(&mut f)?;sw.add_case(&mut f,7_i32,join.incoming((wide,)))?;
    Ok(())
}
