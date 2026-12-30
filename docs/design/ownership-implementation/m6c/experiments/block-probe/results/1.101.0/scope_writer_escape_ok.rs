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

    let _x=header.with_builder(&mut f,|w|w.int_add(wide,1))?;
    Ok(())
}
