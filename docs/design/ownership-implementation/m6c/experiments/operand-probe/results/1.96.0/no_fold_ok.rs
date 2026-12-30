#![forbid(unsafe_code)]
use operand_probe::*;
pub fn test() -> Result<()> {
    make_guard!(key);
    let (mut f,mut entry)=Draft::new(key)?;
    let mut left=f.block()?;
    let mut right=f.block()?;
    let arg=f.arg();
    let four=f.constant(4_i64)?;
    let zero=f.constant(0_i64)?;
    let narrow=f.constant(2_i32)?;
    let base=entry.writer(&mut f).int_add(arg, four)?;
    let mut writer=left.writer(&mut f);
    let mut plain=writer.without_folding();
    let x=plain.int_add(four,four)?;plain.int_add(x,base)?;
    Ok(())
}
