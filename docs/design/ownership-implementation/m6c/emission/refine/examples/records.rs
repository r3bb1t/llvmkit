#![forbid(unsafe_code)]
use refine::*;

struct Access {
    offset: FieldPath<Record, i64>,
}

fn bump<P>(mut e: Emitter<'_, P>, offset: Address<P, i64>) -> Int<P> {
    let old = e.load(offset);
    let next = e.int_add(old, 4i64);
    e.store(next, offset);
    next
}

fn main() -> Result<(), BodyMismatch> {
    let access = Access {
        offset: RecordFields::HEADER.then(HeaderFields::OFFSET),
    };
    let mut storage = Storage::default();
    let mut cx = Context::try_current().unwrap();
    let f = storage
        .module()
        .unwrap()
        .add_function::<fn(i64, i64) -> i64>("update")
        .unwrap();
    let mut entry = f.entry(&mut cx);
    let (seed, index) = entry.params();
    let rows = entry.alloca::<[Record; 4]>()?;
    let i = entry.int_and(index, 3i64);
    let row = entry.array_gep(rows, i);
    let offset = entry.field_gep(row, &access.offset);
    entry.store(seed, offset);
    let next = bump(entry.emitter(), offset);
    let counters = entry.field_gep(row, RecordFields::COUNTERS);
    let slot = entry.array_gep(counters, i);
    entry.store(next, slot);
    let result = entry.load(slot);
    let m = entry.ret(result);
    let ir = m.ir();
    let mut second = Storage::default();
    let f = second
        .module()
        .unwrap()
        .add_function::<fn(i64, i64) -> i64>("update")
        .unwrap();
    let m = f.try_with_entry(|mut entry| {
        let (seed, index) = entry.params();
        let rows = entry.alloca::<[Record; 4]>()?;
        let i = entry.int_and(index, 3i64);
        let row = entry.array_gep(rows, i);
        let offset = entry.field_gep(row, &access.offset);
        entry.store(seed, offset);
        let old = entry.load(offset);
        let next = entry.int_add(old, 4i64);
        entry.store(next, offset);
        let counters = entry.field_gep(row, RecordFields::COUNTERS);
        let slot = entry.array_gep(counters, i);
        entry.store(next, slot);
        let result = entry.load(slot);
        Ok(entry.ret(result))
    })?;
    assert_eq!(ir, m.ir());
    assert!(ir.contains("alloca [4 x %Record]"));
    assert!(ir.contains("ptr %v2, i32 0, i32 0, i32 1"));
    assert!(!ir.contains("inbounds"));
    println!("; case records\n{ir}");
    let mut conflict = Storage::default();
    let mut b = conflict
        .module()
        .unwrap()
        .add_function::<fn(i64)>("conflict")
        .unwrap()
        .entry(&mut cx);
    let _ = b.alloca::<OtherHeader>()?;
    assert!(matches!(
        b.alloca::<[Record; 4]>(),
        Err(BodyMismatch("Header"))
    ));
    let _ = b.alloca::<OtherHeader>()?;
    let text = b.ret_void().ir();
    assert_eq!(text.matches(" = alloca ").count(), 2);
    assert_eq!(text.matches("%Header = type ").count(), 1);
    assert!(!text.contains("%Record"));
    println!("; case conflict\n{text}");
    Ok(())
}
