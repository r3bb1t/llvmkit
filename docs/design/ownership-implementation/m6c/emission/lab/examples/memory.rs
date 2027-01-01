//! Persistent identities and a composed update. This is a compile/verify fixture.
#![forbid(unsafe_code)]
use emission::*;

fn advance<'f, C>(entry: &mut Block<'f, C>, offset: Address<'f, i64>) -> Int<'f> {
    let old = entry.load(offset);
    let next = entry.int_add(old, 4i64);
    entry.store(next, offset);
    next
}
fn record<C>(mut entry: Block<'_, C>) -> C {
    let (x, y, condition) = entry.params();
    let page = entry.alloca::<Page>();
    let header = entry.field_gep(page, PageFields::HEADER);
    let offset = entry.field_gep(header, RecordFields::OFFSET);
    let count = entry.field_gep(header, RecordFields::COUNT);
    entry.store(1i32, count);
    entry.store(x, offset);
    let _ = advance(&mut entry, offset);
    let value = entry.with(|b| advance(b, offset));
    let aggregate = entry.load(header);
    let updated = entry.insert_value(aggregate, value, RecordFields::OFFSET);
    let extracted = entry.extract_value(updated, RecordFields::OFFSET);
    let counters = entry.field_gep(page, PageFields::COUNTERS);
    let index = entry.select(condition, entry.int_value(1), entry.int_value(2));
    let slot = entry.array_gep(counters, index);
    let interpreted = entry.interpret::<i64>(slot.pointer());
    entry.store(extracted, interpreted);
    let reread = entry.load(interpreted);
    assert!(entry.field_at(header, 9).is_err());
    let RecordField::Offset(dynamic) = entry.field_at(header, 1).unwrap() else {
        panic!("fixture field")
    };
    entry.atomic_store(reread, dynamic, AtomicStoreOrdering::Release);
    let current = entry.atomic_load(offset, AtomicLoadOrdering::Acquire);
    let before = entry.atomic_add(offset, y, AtomicRmwOrdering::Monotonic);
    let pair = entry.cmpxchg(
        offset,
        before,
        current,
        CmpXchgSuccessOrdering::AcquireRelease,
        CmpXchgFailureOrdering::Acquire,
    );
    let success = entry.extract_success(pair);
    let original = entry.extract_old(pair);
    entry.fence(FenceOrdering::SequentiallyConsistent);
    let result = entry.select(success, original, current);
    entry.ret(result)
}

struct Saved {
    last: Id<i64>,
}
fn save(blocks: &mut Blocks, n: &BlockId) -> Saved {
    make_guard!(visit);
    let mut b = blocks.open(n, visit).unwrap();
    let x = b.params().0;
    let v = b.int_add(x, 1i64);
    Saved { last: b.id(v) }
}
fn main() {
    let mut store = Storage::default();
    let module = store
        .module()
        .unwrap()
        .define(Declaration(2), |f| record(f.append_block()));
    let text = module.ir();
    assert_eq!(text.matches("add i64 ").count(), 2);
    assert_eq!(text.matches("getelementptr ").count(), 6);
    assert!(text.contains("cmpxchg ptr") && text.contains("acq_rel acquire"));
    println!("; case memory\n{text}");

    let mut blocks = Blocks::default();
    let label = blocks.discover();
    let saved = save(&mut blocks, &label);
    let mut unrelated = Blocks::default();
    let _ = unrelated.discover();
    make_guard!(different_owner);
    assert!(unrelated.open(&label, different_owner).is_none());
    let other = blocks.discover();
    make_guard!(foreign);
    let mut different = blocks.open(&other, foreign).unwrap();
    assert!(matches!(different.admit(&saved.last), Err(WrongBlock)));
    make_guard!(again);
    let mut reopened = blocks.open(&label, again).unwrap();
    let current = reopened.admit(&saved.last).unwrap();
    let a = reopened.int_add(current, 1i64);
    let b = reopened.int_mul(a, 2i64);
    assert!(reopened.ret(b).ir().contains("mul i64 %v1, 2"));
}
