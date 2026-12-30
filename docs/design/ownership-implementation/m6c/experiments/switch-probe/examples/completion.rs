#![forbid(unsafe_code)]
use std::mem::forget;
use switch_probe::*;

fn attempt<'f>(f: Function<'f>, expected: Error) -> Function<'f> {
    let before = format!("{f:?}");
    let failed = f.complete().unwrap_err();
    assert_eq!(failed.reason, expected);
    assert_eq!(format!("{:?}", failed.original), before);
    failed.original
}

fn build<'f>(mut f: Function<'f>, entry: BlockBuilder<'f>) -> Result<()> {
    let (selector, x) = f.parameters();
    let source = entry.id();
    let (side, side_body) = f.append_block::<()>()?;
    let (exit, body) = f.append_block::<()>()?;
    let mut cases = entry.switch(&mut f, selector, &exit)?;
    cases.add_case(&mut f, 1_i32, &exit)?;
    cases.with_cases(&mut f, |c| c.add_case(2_i32, &side))?;
    let mut f = attempt(f, Error::UnfinishedSwitch);
    cases.finish(&mut f)?;
    side_body.br(&mut f, &exit)?;
    let mut f = attempt(f, Error::UnfinishedBlock);
    body.ret(&mut f, 4)?;
    let exit = exit.add_phi::<i64>(&mut f)?;
    exit.add_incoming(&mut f, source, (x,))?;
    let mut f = attempt(f, Error::MissingIncoming);
    // The failed finish did not close the earlier block either.
    let side = side.add_phi::<i64>(&mut f)?;
    let mut f = attempt(f, Error::MissingIncoming);
    side.add_incoming(&mut f, source, (x,))?;
    exit.add_incoming(&mut f, side.id(), (5_i64,))?;
    let done = f.complete().map_err(|e| e.reason)?;
    assert_eq!(done.graph().predecessor_count(exit.id()), 3);
    assert_eq!(done.graph().predecessor_count(side.id()), 1);
    Ok(())
}

fn abandoned<T>(f: Function<'_>, handle: T, error: Error) {
    // The test must remain valid if a handle acquires a destructor.
    forget(handle);
    let _ = attempt(f, error);
}

fn main() -> Result<()> {
    make_guard!(key);
    let (f, entry) = Function::new(key)?;
    build(f, entry)?;
    Function::with(build)?;

    Function::with(|f, entry| {
        abandoned(f, entry, Error::UnfinishedBlock);
        Ok(())
    })?;
    Function::with(|mut f, entry| {
        let (target, body) = f.append_block::<()>()?;
        let (selector, _) = f.parameters();
        let cases = entry.switch(&mut f, selector, &target)?;
        body.ret(&mut f, 0)?;
        abandoned(f, cases, Error::UnfinishedSwitch);
        Ok(())
    })?;
    Function::with(|mut f, entry| {
        let (target, body) = f.append_block::<()>()?;
        entry.br(&mut f, &target)?;
        body.ret(&mut f, 0)?;
        let target = target.add_phi::<i64>(&mut f)?;
        abandoned(f, target, Error::MissingIncoming);
        Ok(())
    })?;
    Function::with(|mut f, entry| {
        let (target, body) = f.append_block::<()>()?;
        entry.ret(&mut f, 1)?;
        body.ret(&mut f, 0)?;
        let target = target.add_phi::<i64>(&mut f)?;
        let done = f.complete().map_err(|e| e.reason)?;
        assert_eq!(done.graph().predecessor_count(target.id()), 0);
        Ok(())
    })?;
    println!("PASS completion, repair, duplicate edges, forgotten authority and empty PHI");
    Ok(())
}
