#![forbid(unsafe_code)]
use block_probe::{Function, Result, ThisBlock, make_guard};

fn main() -> Result<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let again = f.condition();
    let header = f.append_block()?;
    let exit = f.append_block()?;
    entry.br(&mut f, &header)?;

    let header = header
        .cond_br(&mut f, again, ThisBlock, &exit)
        .map_err(|e| e.reason)?;
    let exit = exit.ret(&mut f, 42)?;

    let header_id = header.seal(&mut f).map_err(|e| e.reason)?;
    let exit_id = exit.seal(&mut f).map_err(|e| e.reason)?;
    let done = f.finish().map_err(|e| e.reason)?;
    assert_eq!(done.graph().predecessor_count(header_id), 2);
    assert_eq!(done.graph().predecessor_count(exit_id), 1);
    Ok(())
}
