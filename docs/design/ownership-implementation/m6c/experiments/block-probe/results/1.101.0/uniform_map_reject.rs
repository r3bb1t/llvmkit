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
let mut map=HashMap::<u8,BasicBlock<'_>>::new();
    let header=header.ret(&mut f,1)?;map.insert(1,header);
    Ok(())
}
