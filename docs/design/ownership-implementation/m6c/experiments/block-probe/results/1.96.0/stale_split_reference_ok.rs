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
let to=&header;
    entry.br(&mut f,to)?;let (dest,body)=header.split();
    Ok(())
}
