#![forbid(unsafe_code)]
use operand_probe::{
    AllBlocks, AvailableAt, Constant, Draft, Error, Int, IntId, Node, Result, Writer, make_guard,
};
use std::collections::HashMap;

// A helper shared by both writer kinds. Its public contract exposes only the input types and site.
fn bump<'p, 'f, S: AvailableAt<'p>>(
    w: &mut Writer<'p, 'f, S>,
    x: Int<'f, i64, AllBlocks>,
    step: Int<'f, i64, Constant>,
) -> Result<Int<'f, i64, S>> {
    w.int_add(x, step)
}
fn main() -> Result<()> {
    make_guard!(key);
    let (mut f, mut entry) = Draft::new(key)?;
    let mut left = f.block()?;
    let mut right = f.block()?;
    let arg = f.arg();
    let four = f.constant(4_i64)?;
    let zero = f.constant(0_i64)?;
    let max = f.constant(i32::MAX)?;
    let one = f.constant(1_i32)?;

    let mut start = entry.writer(&mut f);
    let base = start.int_add(arg, four)?;
    let common = start.with_position(|s| bump(s, base, four))?;
    let another = start.int_add(common, arg)?;
    let mut globals = HashMap::from([("base", base), ("entry", another)]);
    globals.insert("arg", arg);
    let kept = *globals.get("base").ok_or(Error::UnknownId)?;
    let mut w = left.writer(&mut f);
    let local = w.int_add(kept, four)?;
    let local2 = w.int_add(local, common)?;
    let local_id = local2.id();
    let folded = w.int_add(four, four)?;
    let overflow = w.int_add(max, one)?;
    let scoped_const = w.with_position(|s| s.int_add(four, folded))?;
    let scoped_id = w.with_position(|s| Ok::<_, Error>(bump(s, base, four)?.id()))?;
    let reused = w.int_add(base, zero)?;
    assert_eq!(reused.id(), base.id());
    let recovered = w.for_all_blocks(reused.id())?.ok_or(Error::UnknownId)?;
    assert!(w.for_all_blocks(local_id)?.is_none());
    let mixed: HashMap<_, IntId<'_, i64>> =
        HashMap::from([("rax", local_id), ("rbx", common.id())]);

    let mut other = right.writer(&mut f);
    let q = other.int_add(base, scoped_const)?;
    let q = other.int_add(q, arg)?;
    let q = other.int_add(q, recovered)?;
    let _used = other.int_add(q, folded)?;
    let _used32 = other.int_add(overflow, one)?;
    assert_eq!(f.checks(), 0);
    assert!(f.trace().contains(&Node::Literal(i64::from(i32::MIN))));
    assert!(f.trace().contains(&Node::Literal(12)));
    println!(
        "PASS across loans: argument, literals, entry additions, scoped results, two-width constant folds"
    );
    println!(
        "PASS 0 implicit availability checks. Explicit scope queries distinguished a reused operand from a local add."
    );
    let mut plain = left.writer(&mut f).without_folding();
    let unfolded = plain.int_add(four, four)?;
    assert!(plain.for_all_blocks(unfolded.id())?.is_none());
    let last = plain.with_position(|q| Ok::<_, Error>(q.int_add(four, four)?.id()))?;
    assert!(plain.for_all_blocks(last)?.is_none());
    let earlier = entry.writer(&mut f).without_folding().int_add(four, four)?;
    let _ = right.writer(&mut f).int_add(earlier, base)?;
    println!(
        "PASS NoFolder emits even with two constants. Entry result remained usable in another block."
    );
    let before = f.trace().len();
    let mut other = right.writer(&mut f);
    let rax = *mixed.get("rax").ok_or(Error::UnknownId)?;
    assert!(matches!(
        other.available(rax),
        Err(Error::NoAvailability { .. })
    ));
    assert!(matches!(
        other.available(scoped_id),
        Err(Error::NoAvailability { .. })
    ));
    assert_eq!(f.trace().len(), before);
    println!("PASS sibling refused raw local IDs, no change to the trace");
    let mut again = left.writer(&mut f);
    let x = again.available(rax)?;
    let mut sum = x;
    for _ in 0..1000 {
        sum = again.int_add(sum, base)?;
    }
    let _out = sum.id();
    assert_eq!(f.checks(), 3);
    println!("PASS original block resumed, 1 explicit admission for 1000 adds");
    println!(
        "Bytes on this target: ID {}, argument {}, constant {}, entry {}, local {}",
        size_of_val(&local_id),
        size_of_val(&arg),
        size_of_val(&four),
        size_of_val(&base),
        size_of::<Int<'_, i64, operand_probe::ThisWriter<'_>>>()
    );
    Ok(())
}
