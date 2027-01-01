//! A dynamic branch table and a late PHI predecessor. Only the driver chooses control flow.
#![forbid(unsafe_code)]
use emission::*;

fn build(mut f: Flow<'_, '_>, use_switch: bool) {
    let entry = f.entry();
    let left = f.arm(Arm::Left);
    let right = f.arm(Arm::Right);
    let join = f.join();
    let callee = f.binary();
    let tail = f.next_function();
    make_guard!(visit);
    let b = f.block(entry, visit).unwrap();
    let (x, _, c) = b.params();
    if use_switch {
        let Err((b, DuplicateCase(7))) = b.switch(x, left, [(7, right), (7, left)]) else {
            panic!("duplicate")
        };
        assert!(b.switch(x, left, [(7, right), (9, right)]).is_ok());
    } else {
        b.cond_br(c, left, right);
    }
    f.with_block(left, |mut a| {
        let (x, y, _) = a.params();
        let sum = a.call(callee, (x, y));
        a.br(join, sum);
    })
    .unwrap();
    f.with_block(join, |mut exit| {
        let input = exit.parameter();
        let value = exit.int_add(input, 4i64);
        let (_, y, c) = exit.params();
        exit.musttail_ret(tail, (value, y, c));
    })
    .unwrap();
    // A new incoming edge can arrive after the destination's return.
    make_guard!(other);
    let mut b = f.block(right, other).unwrap();
    let (_, y, _) = b.params();
    let twice = b.int_mul(y, 2i64);
    b.br(join, twice);
}
fn main() {
    for flag in [false, true] {
        let mut storage = FunctionStorage::default();
        storage.scope(|f| build(f, flag));
        let ir = storage.completed().unwrap().ir();
        assert!(ir.contains("%input = phi i64 [ %lv0, %left ], [ %rv0, %right ]"));
        assert!(ir.contains("musttail call") && ir.contains("ret i64 %tail"));
        println!("; case flow_{flag}\n{ir}");
    }
    let mut storage = FunctionStorage::default();
    make_guard!(owner);
    let mut f = storage.open(owner);
    let entry = f.entry();
    f.with_block(entry, |mut b| {
        let x = b.params().0;
        b.int_add(x, 1i64);
        // Return early. The ordinary example separately exercises mem::forget.
    })
    .unwrap();
    assert!(storage.completed().is_none());
}
