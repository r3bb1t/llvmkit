#![forbid(unsafe_code)]
use block_probe::{Function, Result, make_guard};

fn main() -> Result<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let (selector, arg) = f.parameters();
    let (fallback, fallback_body) = f.append_block::<()>()?.split();
    let (join, body) = f.append_block::<(i64,)>()?.split();

    let mut switch = entry.switch(&mut f, selector, &fallback)?;
    switch.add_case(&mut f, 1_i32, join.incoming((arg,)))?;

    // Both block bodies can finish while the switch remains open.
    body.ret(&mut f, 42)?;
    fallback_body.ret(&mut f, 0)?;

    // A second case from this source must supply the same PHI value.
    switch.with_cases(&mut f, |cases| cases.add_case(2_i32, join.incoming((arg,))))?;
    switch.add_case(&mut f, 3_i32, &fallback)?;

    let id = switch.finish(&mut f)?;
    // This example abandons the whole draft on error. For repair see late_phi.
    let joined = join.seal(&mut f).map_err(|e| e.reason)?;
    fallback.seal(&mut f).map_err(|e| e.reason)?;
    let completed = f.finish().map_err(|e| e.reason)?;
    assert_eq!(completed.graph().case_count(id)?, 3);
    assert_eq!(completed.graph().predecessor_count(joined), 2);
    Ok(())
}
