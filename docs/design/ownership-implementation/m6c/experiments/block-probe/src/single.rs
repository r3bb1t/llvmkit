use block_probe::*;
use std::collections::HashMap;
use std::mem::size_of_val;

fn loop_body<'f>(
    header: BasicBlock<'f, (i64,)>,
    f: &mut Function<'f>,
    exit: &BasicBlock<'f>,
) -> Result<BasicBlock<'f, (i64,), Terminated>> {
    let again = f.condition();
    let (_, arg) = f.parameters();
    header
        .cond_br(f, again, ThisBlock.incoming((arg,)), exit)
        .map_err(|e| e.reason)
}

// Both creation styles call the very same loop helper.
fn one_loop<'f>(mut f: Function<'f>, entry: BlockBuilder<'f>) -> Result<()> {
    let header = f.append_block::<(i64,)>()?;
    let exit = f.append_block::<()>()?;
    let before = header.id();
    let mut pending = HashMap::from([(1, header)]);
    let id = pending.get(&1).ok_or(Error::MissingRecord)?.id();
    assert_eq!(id, before);
    let header = pending.remove(&1).ok_or(Error::MissingRecord)?;
    entry.br(&mut f, header.incoming((0_i64,)))?;
    let header = loop_body(header, &mut f, &exit)?;
    let exit = exit.ret(&mut f, 42)?;
    let mut destinations = HashMap::from([(1, header)]);
    let header = destinations.remove(&1).ok_or(Error::MissingRecord)?;
    assert_eq!(before, header.id());
    assert_eq!(f.predecessor_count(before), 2);
    let h = header.seal(&mut f).map_err(|e| e.reason)?;
    let x = exit.seal(&mut f).map_err(|e| e.reason)?;
    let done = f.finish().map_err(|e| e.reason)?;
    assert_eq!(done.graph().predecessor_count(h), 2);
    assert_eq!(done.graph().predecessor_count(x), 1);
    Ok(())
}

fn growing_switch() -> Result<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let (selector, _) = f.parameters();
    let dispatch = f.append_block::<()>()?;
    let join = f.append_block::<(i64,)>()?;
    let exit = f.append_block::<()>()?;
    let sizes = (size_of_val(&dispatch), size_of_val(&ThisBlock));
    entry.br(&mut f, &dispatch)?;
    let (dispatch, mut sw) = dispatch.switch(&mut f, selector, ThisBlock)?;
    sw.add_case(&mut f, 0_i32, &exit)?;
    let mut suspended = HashMap::from([(0, sw)]);
    let join = join.ret(&mut f, 3)?;
    let exit = exit.seal(&mut f).map_err(|e| e.reason)?;
    // Sealing only the incoming side leaves a usable body.
    exit.ret(&mut f, 0)?;
    sw = suspended.remove(&0).ok_or(Error::MissingRecord)?;
    sw.add_case(&mut f, 1_i32, &dispatch)?;
    sw.with_cases(&mut f, |cases| {
        cases.add_case(2_i32, join.incoming((55_i64,)))
    })?;
    let d = dispatch.seal(&mut f).map_err(|e| e.reason)?;
    assert_eq!(
        sw.add_case(&mut f, 3_i32, join.incoming((6_i64,))),
        Err(Error::ConflictingPhi)
    );
    sw.add_case(&mut f, 3_i32, join.incoming((55_i64,)))?;
    let switch_id = sw.finish(&mut f)?;
    println!(
        "Bytes on this target | BasicBlock {}, terminated {}, ThisBlock {}",
        sizes.0,
        size_of_val(&join),
        sizes.1
    );
    let j = join.seal(&mut f).map_err(|e| e.reason)?;
    let g = f.finish().map_err(|e| e.reason)?;
    assert_eq!(g.graph().case_count(switch_id)?, 4);
    assert_eq!(g.graph().predecessor_count(d), 3);
    assert_eq!(g.graph().predecessor_count(j), 2);
    Ok(())
}

fn late() -> Result<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let source = entry.id();
    let again = f.condition();
    let header = f.append_block::<()>()?;
    let exit = f.append_block::<()>()?;
    entry.br(&mut f, &header)?;
    let header = header
        .cond_br(&mut f, again, ThisBlock, &exit)
        .map_err(|e| e.reason)?;
    let exit = exit.ret(&mut f, 0)?;
    let header = header.add_phi::<i64>(&mut f)?;
    header.add_incoming(&mut f, source, (0_i64,))?;
    let err = header.seal(&mut f).unwrap_err();
    assert_eq!(err.reason, Error::MissingIncoming);
    let header = err.original;
    header.add_incoming(&mut f, header.id(), (9_i64,))?;
    let h = header.seal(&mut f).map_err(|e| e.reason)?;
    exit.seal(&mut f).map_err(|e| e.reason)?;
    let done = f.finish().map_err(|e| e.reason)?;
    assert_eq!(done.graph().predecessor_count(h), 2);
    Ok(())
}

fn conflict() -> Result<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let again = f.condition();
    let header = f.append_block::<(i64,)>()?;
    entry.br(&mut f, header.incoming((0_i64,)))?;
    let err = header
        .cond_br(
            &mut f,
            again,
            ThisBlock.incoming((1_i64,)),
            ThisBlock.incoming((2_i64,)),
        )
        .unwrap_err();
    assert_eq!(err.reason, Error::ConflictingPhi);
    let header = err.original;
    assert_eq!(f.predecessor_count(header.id()), 1);
    let header = header
        .cond_br(
            &mut f,
            again,
            ThisBlock.incoming((1_i64,)),
            ThisBlock.incoming((1_i64,)),
        )
        .map_err(|e| e.reason)?;
    let id = header.seal(&mut f).map_err(|e| e.reason)?;
    let done = f.finish().map_err(|e| e.reason)?;
    assert_eq!(done.graph().predecessor_count(id), 3);
    Ok(())
}

// The label remains at a stable type in one map while the work queue owns bodies.
fn one_map(n: usize) -> Result<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let (selector, _) = f.parameters();
    let (root, root_body) = f.append_block::<()>()?.split();
    let mut labels = HashMap::from([(0, root)]);
    let mut bodies = HashMap::from([(0, root_body)]);
    let mut sw = entry.switch(
        &mut f,
        selector,
        labels.get(&0).ok_or(Error::MissingRecord)?,
    )?;
    for index in 0..n {
        let (label, body) = f.append_block::<()>()?.split();
        labels.insert(index + 1, label);
        bodies.insert(index + 1, body);
        let source = bodies.remove(&index).ok_or(Error::MissingRecord)?;
        let dest = labels.get(&(index + 1)).ok_or(Error::MissingRecord)?;
        source.br(&mut f, dest)?;
        let case = i32::try_from(index).map_err(|_| Error::Storage)?;
        sw.add_case(
            &mut f,
            case,
            labels.get(&index).ok_or(Error::MissingRecord)?,
        )?;
    }
    bodies
        .remove(&n)
        .ok_or(Error::MissingRecord)?
        .ret(&mut f, 8)?;
    sw.finish(&mut f)?;
    for (index, label) in labels {
        let id = label.seal(&mut f).map_err(|e| e.reason)?;
        assert_eq!(f.predecessor_count(id), if index < n { 2 } else { 1 });
    }
    let _done = f.finish().map_err(|e| e.reason)?;
    Ok(())
}

fn add<'f>(builder: &mut IrBuilder<'_, 'f>, x: IntValue<'f, i64>) -> Result<IntValueId<'f, i64>> {
    builder.int_add(x, 4_i64)
}

fn writers() -> Result<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let (selector, arg) = f.parameters();
    let header = f.append_block()?;
    let exit = f.append_block()?;
    let mut switch = entry.switch(&mut f, selector, &header)?;
    let first = add(&mut header.builder(&mut f), arg)?;
    let second = header.with_builder(&mut f, |w| add(w, arg))?;
    let last = header.builder(&mut f).int_add(arg, 7)?;
    assert_ne!(first, second);
    assert_eq!(f.add_rhs(first), Some(4));
    let header = header.br(&mut f, &exit)?;
    switch.add_case(&mut f, 4_i32, &header)?;
    switch.finish(&mut f)?;
    header.seal(&mut f).map_err(|e| e.reason)?;
    let exit = exit.seal(&mut f).map_err(|e| e.reason)?;
    let exit_id = exit.with_builder(&mut f, |w| add(w, arg))?;
    exit.ret(&mut f, 9)?;
    let done = f.finish().map_err(|e| e.reason)?;
    assert_eq!(done.graph().add_rhs(exit_id), Some(4));
    assert_eq!(done.graph().add_rhs(last), Some(7));
    assert_eq!(done.graph().add_rhs(second), Some(4));
    println!("PASS inferred plain blocks, ordinary and scoped helper, retained add IDs");
    Ok(())
}

pub fn run() -> Result<()> {
    writers()?;
    make_guard!(key);
    let (f, entry) = Function::new(key)?;
    one_loop(f, entry)?;
    Function::with(one_loop)?;
    growing_switch()?;
    late()?;
    conflict()?;
    for n in [0, 1, 37, 1000] {
        one_map(n)?;
    }
    println!(
        "PASS single block, typed self-edges, both creation styles, late PHI, recoverable conflict, split maps"
    );
    Ok(())
}
