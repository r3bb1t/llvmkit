//! Separate client for scope.rs. The application owns the work and state.
#![forbid(unsafe_code)]
use scope::{BlockBuilder, Integer, Module, ModuleBuilder, Saved};
use std::collections::HashMap;

enum Lifted {}
enum Final {}

struct Job<R> {
    module: Module<R>,
    saved: Saved<R>,
}

fn twice<'id, R>(block: &mut BlockBuilder<'_, 'id, R>, x: Integer<'id, R>) -> Integer<'id, R> {
    block.int_add(x, x)
}

fn emit(mut module: ModuleBuilder<'_, Lifted>) -> Job<Lifted> {
    let mut values = HashMap::new();
    {
        let mut block = module.entry();
        let input = block.arg();
        values.insert(0, twice(&mut block, input));
    }
    // Both the block writer and its mutable borrow ended. Interleave
    // observation, another ordinary loan and the closure form.
    let first = values[&0];
    let saved = module.save(first);
    let second = twice(&mut module.entry(), first);
    let result = module.with_entry(|block| block.int_add(first, second));
    Job {
        module: module.finish(result),
        saved,
    }
}

fn lift() -> Job<Lifted> {
    ModuleBuilder::scope(emit)
}

fn compare(a: &Job<Lifted>, b: &Job<Lifted>) {
    assert_eq!(a.module.evaluate(7), 42);
    assert_eq!(b.module.evaluate(8), 48);
    assert_eq!(a.module.lookup(&a.saved), Some(1));
    assert_eq!(b.module.lookup(&b.saved), Some(1));
    assert_eq!(b.module.lookup(&a.saved), None);
}

fn storable<T: 'static>(_: &T) {}

fn nested() {
    ModuleBuilder::<Lifted>::scope(|mut a| {
        let x = a.entry().arg();
        let mut table = HashMap::from([(0, x)]);
        ModuleBuilder::<Lifted>::scope(|mut b| {
            let y = b.entry().arg();
            let z = twice(&mut b.entry(), y);
            table.insert(1, x);
            assert_eq!(b.finish(z).evaluate(3), 6);
        });
        assert_eq!(a.finish(table[&1]).evaluate(5), 5);
    });
}

#[cfg(ordinary)]
fn ordinary() {
    use generativity::make_guard;
    make_guard!(a_key);
    make_guard!(b_key);
    let mut a = ModuleBuilder::<Lifted>::new(a_key.into());
    let mut b = ModuleBuilder::<Lifted>::new(b_key.into());
    let x = a.entry().arg();
    let y = b.entry().arg();
    let twice_y = twice(&mut b.entry(), y);
    let twice_x = twice(&mut a.entry(), x);
    assert_eq!(a.finish(twice_x).evaluate(11), 22);
    assert_eq!(b.finish(twice_y).evaluate(12), 24);
    make_guard!(key);
    let built = emit(ModuleBuilder::new(key.into()));
    compare(&built, &lift());
}

fn main() {
    let first = lift();
    let second = lift();
    let jobs = [first, second];
    storable(&jobs);
    compare(&jobs[0], &jobs[1]);
    nested();
    #[cfg(ordinary)]
    ordinary();
    let output = ModuleBuilder::<Final>::scope(|mut m| {
        let x = m.entry().arg();
        m.finish(x)
    });
    assert_eq!(output.evaluate(10), 10);
    println!("PASS independent visits, nested builds, two owned results and foreign lookup");
}
