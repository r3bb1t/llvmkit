#![forbid(unsafe_code)]
use block_probe::*;
use std::collections::HashMap;
use std::mem::{forget, size_of_val};

// The same ordinary helper serves a named loan and a callback loan.
fn add_branch<'f>(
    cases: &mut SwitchCases<'_, 'f, i32>,
    key: i32,
    dest: &BlockLabel<'f, (i64,)>,
    value: IntValue<'f, i64>,
) -> Result<()> {
    cases.add_case(key, dest.incoming((value,)))
}

struct Worklist<'f> {
    switches: HashMap<u32, SwitchInst<'f, i32>>,
    targets: HashMap<u32, BlockLabel<'f, (i64,)>>,
}

fn ordinary<'f>(mut f: Function<'f>, entry: BlockBuilder<'f>, count: i32) -> Result<()> {
    let (selector, arg) = f.parameters();
    let (fallback, fallback_body) = f.append_block::<()>()?.split();
    let (join, body) = f.append_block::<(i64,)>()?.split();
    let join_id = join.id();
    let mut switch = entry.switch(&mut f, selector, &fallback)?;
    let id = switch.id();
    switch.add_case(&mut f, 0_i32, join.incoming((arg,)))?;
    let mut work = Worklist {
        switches: HashMap::from([(0, switch)]),
        targets: HashMap::from([(1, join)]),
    };

    // The graph is free. Terminate Join before its final predecessor arrives.
    body.ret(&mut f, 42)?;
    fallback_body.ret(&mut f, -1)?;
    let (other, other_body) = f.append_block::<(i32, i64)>()?.split();
    let id2 = other.id();
    let mut second = other_body.switch(
        &mut f,
        arg,
        work.targets
            .get(&1)
            .ok_or(Error::MissingRecord)?
            .incoming((5_i64,)),
    )?;
    second.add_case(&mut f, 99_i64, &fallback)?;
    second.finish(&mut f)?;
    fallback.seal(&mut f).map_err(|e| e.reason)?;

    // Reacquire the first switch. Repeated cases may target a shared block.
    let mut switch = work.switches.remove(&0).ok_or(Error::MissingRecord)?;
    let join = work.targets.remove(&1).ok_or(Error::MissingRecord)?;
    let n = std::mem::size_of_val(&join_id);
    if count == 0 {
        println!(
            "Bytes on this target | BlockId {n}, BlockLabel {}, BlockBuilder {}, SwitchInst {}, SwitchId {}",
            size_of_val(&join),
            std::mem::size_of::<BlockBuilder<'_>>(),
            size_of_val(&switch),
            size_of_val(&id)
        );
    }
    let before = f.case_count(id)?;
    assert_eq!(
        switch.add_case(&mut f, 0_i32, other.incoming((2_i32, arg))),
        Err(Error::DuplicateCase)
    );
    assert_eq!(
        switch.add_case(&mut f, 1_i32, join.incoming((5_i64,))),
        Err(Error::ConflictingPhi)
    );
    assert_eq!(f.case_count(id)?, before);
    assert_eq!(f.predecessor_count(id2), 0);
    // Retry the same key with the same incoming definition as the earlier edge.
    switch.add_case(&mut f, ConstantInt::new(1_i32), join.incoming((arg,)))?;
    switch.add_case(&mut f, 2_i32, other.incoming((selector, 9_i64)))?;
    other.seal(&mut f).map_err(|e| e.reason)?;
    for key in 0..count {
        add_branch(&mut switch.cases(&mut f), 3 + key, &join, arg)?;
    }
    let saved = switch.with_cases(&mut f, |cases| {
        add_branch(cases, 3 + count, &join, arg)?;
        Ok(cases.id())
    })?;
    assert_eq!(id, saved);
    assert_eq!(f.predecessor_count(join_id), 4 + count as usize);
    assert_eq!(f.case_count(saved)?, 4 + count as usize);
    // Closing predecessors need not coincide with finishing the source switch.
    join.seal(&mut f).map_err(|e| e.reason)?;
    let (last, last_body) = f.append_block::<()>()?.split();
    switch.add_case(&mut f, 4 + count, &last)?;
    switch.finish(&mut f)?;
    last.seal(&mut f).map_err(|e| e.reason)?;
    last_body.ret(&mut f, 0)?;
    let closed = f.finish().map_err(|e| e.reason)?;
    assert_eq!(closed.selector_bits(saved), Some(32));
    assert_eq!(closed.return_constant(join_id), Some(42));
    assert_eq!(closed.graph().case_count(id)?, 5 + count as usize);
    println!(
        "PASS {count} runtime loop iterations, interleaved switches, typed targets, direct and scoped calls"
    );
    Ok(())
}

fn late_phi() -> Result<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let (condition, _) = f.parameters();
    let source = entry.id();
    let (join, body) = f.append_block::<()>()?.split();
    let (side, side_body) = f.append_block::<()>()?.split();
    let side_id = side.id();
    let mut switch = entry.switch(&mut f, condition, &join)?;
    switch.add_case(&mut f, 0_i32, &join)?;
    switch.add_case(&mut f, 1_i32, &side)?;
    side_body.br(&mut f, &join)?;
    side.seal(&mut f).map_err(|e| e.reason)?;
    body.ret(&mut f, 7)?;
    assert_eq!(f.predecessor_count(join.id()), 3);
    let join = join.add_phi::<i64>(&mut f)?;
    assert_eq!(
        join.add_incoming(&mut f, join.id(), (7_i64,)),
        Err(Error::NotPredecessor)
    );
    join.add_incoming(&mut f, source, (5_i64,))?;
    assert_eq!(
        join.add_incoming(&mut f, source, (5_i64,)),
        Err(Error::AlreadySupplied)
    );
    let refused = join.seal(&mut f).unwrap_err();
    assert_eq!(refused.reason, Error::MissingIncoming);
    let join = refused.original;
    join.add_incoming(&mut f, side_id, (9_i64,))?;
    switch.add_case(&mut f, 2_i32, join.incoming((5_i64,)))?;
    assert_eq!(f.predecessor_count(join.id()), 4);
    switch.finish(&mut f)?;
    join.seal(&mut f).map_err(|e| e.reason)?;
    let _closed = f.finish().map_err(|e| e.reason)?;
    println!(
        "PASS late PHI, parallel edges, rejected premature seal, repair, new case and successful seal"
    );
    Ok(())
}

fn check_abandoned<T>(f: Function<'_>, open: T, expected: Error) {
    // Completion must also work correctly for types that acquire destructors later.
    forget(open);
    assert_eq!(f.finish().unwrap_err().reason, expected);
}

fn abandoned() -> Result<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let (condition, _) = f.parameters();
    let (exit, body) = f.append_block::<()>()?.split();
    let switch = entry.switch(&mut f, condition, exit.incoming(()))?;
    body.ret(&mut f, 0)?;
    exit.seal(&mut f).map_err(|e| e.reason)?;
    check_abandoned(f, switch, Error::UnfinishedSwitch);
    make_guard!(other);
    let (f, entry) = Function::new(other)?;
    check_abandoned(f, entry, Error::UnfinishedBlock);
    make_guard!(third);
    let (mut f, entry) = Function::new(third)?;
    let (dest, body) = f.append_block::<()>()?.split();
    entry.br(&mut f, dest.incoming(()))?;
    body.ret(&mut f, 0)?;
    let refused = f.finish().unwrap_err();
    assert_eq!(refused.reason, Error::UnsealedBlock);
    let mut f = refused.original;
    dest.seal(&mut f).map_err(|e| e.reason)?;
    let _closed = f.finish().map_err(|e| e.reason)?;
    println!(
        "PASS forgotten switch and body blocked completion, unsealed block detected and repaired"
    );
    Ok(())
}

mod single;
fn main() -> Result<()> {
    single::run()?;
    for count in [0, 1, 37, 1000] {
        make_guard!(key);
        let (f, entry) = Function::new(key)?;
        ordinary(f, entry, count)?;
    }
    Function::with(|f, entry| ordinary(f, entry, 11))?;
    late_phi()?;
    abandoned()
}
