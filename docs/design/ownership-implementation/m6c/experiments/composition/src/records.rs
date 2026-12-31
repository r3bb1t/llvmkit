//! The caller gets the actual field selectors from LLVMKit.
use composition::{
    Address, AddressId, BlockBuilder, Edit, Field, Layout, Start, Value, Visit, Word, Writer,
    make_guard,
};
use llvmkit_ir::{IrStruct, StructSchema};

#[derive(IrStruct)]
struct Record {
    count: i32,
    offset: i64,
}

#[derive(IrStruct)]
#[llvmkit(name = "Record")]
struct Other {
    count: i32,
    offset: i64,
}

#[derive(IrStruct)]
#[llvmkit(name = "Record", packed)]
struct Packed {
    count: i32,
    offset: i64,
}

struct Locals;
struct State<'f, P> {
    input: Value<'f, i64, P>,
    saved: Option<Address<'f, i64, P>>,
}
impl<'f> Layout<'f> for Locals {
    type State<P> = State<'f, P>;
    fn start<P>(self, input: Value<'f, i64, P>) -> State<'f, P> {
        State { input, saved: None }
    }
}

fn copy_field<'f, T: Word, P>(
    emit: &mut Writer<'_, 'f, P>,
    from: Address<'f, T, P>,
    to: Address<'f, T, P>,
) {
    let value = emit.load(from);
    emit.store(value, to);
}

fn advance<'f, P>(emit: &mut Writer<'_, 'f, P>, offset: Address<'f, i64, P>, iterations: u32) {
    for _ in 0..iterations {
        let old = emit.load(offset);
        let next = emit.int_add(old, 4i64);
        emit.store(next, offset);
    }
}

fn prepare<'f, P>(visit: Visit<'_, 'f, Locals, P>, iterations: u32) -> AddressId<'f, i64> {
    let Visit {
        block: mut emit,
        state,
    } = visit;
    let record = emit.alloca::<Record>();
    let offset = emit.field_gep(record, RecordFields::OFFSET);
    emit.store(0i64, offset);
    advance(&mut emit, offset, iterations);
    assert_eq!(offset.alignment(), 8);

    // Check an independently selected field aliases the static projection.
    let count = emit.field_gep(record, RecordFields::COUNT);
    let initial = Record {
        count: 7,
        offset: -3,
    };
    emit.store(initial.count, count);
    assert!(emit.field_at(record, u32::MAX).is_none());
    for index in 0..2 {
        match emit.field_at(record, index) {
            Some(Field::I32(addr)) => {
                assert_eq!(index, 0);
                copy_field(&mut emit, addr, count);
            }
            Some(Field::I64(addr)) => {
                assert_eq!(index, 1);
                advance(&mut emit, addr, 1);
            }
            None => panic!("missing declared field"),
        }
    }

    // Different allocation of the same type, then a different nominal type
    // with an identical printed name and physical layout.
    let duplicate = emit.alloca::<Record>();
    let second = emit.field_gep(duplicate, RecordFields::OFFSET);
    emit.store(initial.offset, second);
    let sentinel = Other {
        count: -8,
        offset: -11,
    };
    let other = emit.alloca::<Other>();
    let other_addr = emit.field_gep(other, OtherFields::OFFSET);
    emit.store(sentinel.offset, other_addr);
    copy_field(&mut emit, other_addr, second);
    let other_count = emit.field_gep(other, OtherFields::COUNT);
    emit.store(sentinel.count, other_count);

    // Exercise a pass whose only use of this add is a store.
    let packed = emit.alloca::<Packed>();
    let low = emit.field_gep(packed, PackedFields::COUNT);
    let high = emit.field_gep(packed, PackedFields::OFFSET);
    let host = Packed {
        count: 17,
        offset: 0,
    };
    assert_eq!((low.alignment(), high.alignment()), (8, 4));
    emit.store(host.count, low);
    let copy = emit.int_add(state.input, host.offset);
    emit.store(copy, high);
    let restored = emit.load(high);
    let partial = emit.load(offset);
    let sum = emit.int_add(partial, restored);
    emit.store(sum, offset);
    state.saved = Some(offset);
    offset.id()
}

fn resume<'f, P>(
    mut visit: Visit<'_, 'f, Locals, P>,
    id: AddressId<'f, i64>,
) -> Result<(), String> {
    let saved = visit.state.saved.ok_or("caller omitted setup")?;
    assert!(saved.id() == id);
    advance(&mut visit.block, saved, 1);
    Ok(())
}

fn complete<P>(mut tail: BlockBuilder<'_, '_, Locals, P>) -> Result<(), String> {
    let Visit { mut block, state } = tail.parts();
    let answer = block.load(state.saved.ok_or("missing saved address")?);
    tail.ret(answer);
    Ok(())
}

fn build(
    start: Start<'_>,
    scoped_start: bool,
    scoped_end: bool,
    iterations: u32,
) -> Result<(String, String), String> {
    let (mut draft, mut entry) = start.begin(Locals);
    let id = if scoped_start {
        entry.with_builder(&mut draft, |visit| prepare(visit, iterations))
    } else {
        prepare(entry.builder(&mut draft), iterations)
    };
    if scoped_end {
        entry.with_builder(&mut draft, |visit| resume(visit, id))?;
        // Instantiate P inside the callback, after the site is known.
        entry.with_owned_builder(&mut draft, |tail| complete(tail))?;
    } else {
        resume(entry.builder(&mut draft), id)?;
        complete(entry.into_builder(&mut draft))?;
    }
    let mut module = draft.finish().map_err(|(_, e)| e)?;

    let before = module.to_string();
    assert_eq!(before.matches(" = type ").count(), 3);
    assert_eq!(before.matches(" = type { i32, i64 }").count(), 2);
    assert_eq!(before.matches(" = type <{ i32, i64 }>").count(), 1);
    assert_eq!(before.matches(" = alloca ").count(), 4);
    assert_eq!(before.matches(" = getelementptr ").count(), 9);
    assert_eq!(before.matches("align 4\n").count(), 2);
    assert!(!before.contains("inbounds"));
    let check = |m: &composition::Module<'_>| {
        for x in [i64::MIN, -9, 0, 1, i64::MAX] {
            let expected = x.wrapping_add(4 * (i64::from(iterations) + 2));
            assert_eq!(m.evaluate(x), Some(expected), "record input {x}");
        }
    };
    check(&module);
    let plan = module
        .adds()
        .find_map(|a| a.remove_zero())
        .ok_or("missing copy")?;
    assert_eq!(module.apply(plan)?, Edit::Applied);
    check(&module);
    let after = module.to_string();
    assert!(after.contains("store i64 %arg, ptr "));
    Ok((before, after))
}

pub fn exercise() -> Result<(), String> {
    assert_eq!(Record::NAME, Other::NAME);
    assert_eq!(Record::NAME, Packed::NAME);
    for iterations in [0, 1, 3, 10] {
        make_guard!(key);
        let result = build(Start::new(key), false, false, iterations)?;
        make_guard!(another);
        assert_eq!(result, build(Start::new(another), false, true, iterations)?);
        for scoped_end in [true, false] {
            assert_eq!(
                result,
                Start::scope(|s| build(s, true, scoped_end, iterations))?
            );
        }
        if iterations == 1 {
            println!("record after\n{}", result.1);
        }
    }

    // Verification alone cannot enforce the frontend's access contract.
    // Only parse and verify this IR. Do not execute it.
    let different_access = "define i64 @widths(ptr %p) {
        store i32 1, ptr %p, align 4
        %x = load i64, ptr %p, align 4
        ret i64 %x
    }";
    llvmkit_asmparser::parse_assembly(different_access, |m, _| m.verify_borrowed())
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    println!("checked records, mixed loans, layout, dynamic projection and store rewrite");
    Ok(())
}
