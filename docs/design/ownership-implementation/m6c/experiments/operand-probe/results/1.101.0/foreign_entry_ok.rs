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
    make_guard!(other);let (mut g,mut e)=Draft::new(other)?;let a=g.arg();let z=e.writer(&mut g).int_add(a,a)?;
    writer.int_add(base,base)?;
    Ok(())
}
