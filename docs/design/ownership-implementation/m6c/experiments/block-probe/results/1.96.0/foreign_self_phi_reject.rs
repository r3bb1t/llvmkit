#![forbid(unsafe_code)]
use block_probe::*;
use std::collections::HashMap;
pub fn trial()->Result<()> {
    make_guard!(key);
    let (mut f,entry)=Function::new(key)?;
    let (selector,wide)=f.parameters();
    let test=f.condition();
    let header=f.append_block::<()>()?;
    let join=f.append_block::<(i64,)>()?;
    let exit=f.append_block::<()>()?;
    make_guard!(key2);
    let (mut g,other)=Function::new(key2)?;
    let target=g.append_block::<()>()?;

    let _done=join.cond_br(&mut f,test,ThisBlock.incoming((g.parameters().1,)),&exit).map_err(|e|e.reason)?;
    Ok(())
}
