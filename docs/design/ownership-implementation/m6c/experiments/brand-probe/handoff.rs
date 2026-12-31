//! D7 caller. Name the experimental crate differently and use only its API.
#![forbid(unsafe_code)]
use kit::{Integer, Module, ModuleBuilder, module_builder};
use std::collections::HashMap;

enum Lifted {}

struct Work<'id> {
    builder: ModuleBuilder<'id, Lifted>,
    values: HashMap<u32, Integer<'id, Lifted>>,
}

fn start(mut builder: ModuleBuilder<'_, Lifted>) -> Work<'_> {
    let arg = builder.entry().arg();
    Work {
        builder,
        values: HashMap::from([(0, arg)]),
    }
}

fn step(work: &mut Work<'_>) {
    let x = work.values[&0];
    let sum = work.builder.entry().int_add(x, x);
    work.values.insert(0, sum);
}

fn finish(mut work: Work<'_>) -> Module<Lifted> {
    let x = work.values[&0];
    let result = work.builder.with_entry(|block| block.int_add(x, x));
    work.builder.finish(result)
}

fn run(builder: ModuleBuilder<'_, Lifted>) -> Module<Lifted> {
    let mut work = start(builder);
    step(&mut work);
    finish(work)
}

fn ordinary() -> Module<Lifted> {
    module_builder!(builder: Lifted);
    run(builder)
}

fn main() {
    module_builder!(first: Lifted);
    module_builder!(second: Lifted);
    let mut a = start(first);
    let mut b = start(second);
    step(&mut a);
    step(&mut b);
    step(&mut a);
    assert_eq!(finish(a).evaluate(3), 24);
    assert_eq!(finish(b).evaluate(3), 12);

    // Revisit the same expansion site while its previous output is alive.
    let done = [ordinary(), ordinary(), ModuleBuilder::scope(run)];
    for module in done {
        assert_eq!(module.evaluate(3), 12);
    }
    println!("PASS caller-owned work, independent visits and repeated construction");
}
