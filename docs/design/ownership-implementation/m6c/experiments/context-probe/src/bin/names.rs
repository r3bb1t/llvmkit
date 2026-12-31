//! Rust-specific naming and ownership controls. Closest LLVM example:
//! llvm/unittests/IR/IRBuilderTest.cpp, NoFolderNames. It has no paired
//! Rust methods, embedded-NUL normalization or compile-time void constraint.
#![forbid(unsafe_code)]
use context_probe::{AddFlags, BlockBuilder, BuilderContext, Graph, Id, LOG, TRANSFORM};

enum Compile {}

fn named<K>(block: &mut BlockBuilder<'_, K>) -> Id<i64> {
    let x = block.arg();
    let sum = block.int_add_named(x, x, "sum");
    let folded = block.int_add_named(sum, block.zero(), "sum");
    assert_eq!(folded.id(), sum.id());
    let product = block.with_position(|w| w.int_mul_named(folded, x, "sum"));
    let flags = AddFlags { nsw: true };
    let next = block.int_add_with_flags_named(product, x, flags, "rax\0lo");
    let value = block.call_named(TRANSFORM, next, "rax_lo");
    block.call(LOG, value);
    block.int_add(value, x).id()
}

fn unnamed<K>(block: &mut BlockBuilder<'_, K>) {
    let x = block.arg();
    let sum = block.int_add(x, x);
    let folded = block.int_add(sum, block.zero());
    assert_eq!(folded.id(), sum.id());
    let product = block.int_mul(folded, x);
    let next = block.int_add_with_flags(product, x, AddFlags { nsw: true });
    let value = block.call(TRANSFORM, next);
    block.call(LOG, value);
    let _last = block.int_add(value, x);
}

fn main() {
    let mut context = BuilderContext::<Compile>::acquire().unwrap();
    let mut ordinary = Graph::new().unwrap();
    let mut scoped = Graph::new().unwrap();
    let mut plain = Graph::new().unwrap();

    let saved = named(&mut ordinary.entry(&mut context));
    scoped.with_entry(named);
    plain.with_entry(unnamed);

    let expected = [
        Some("sum"),
        Some("sum1"),
        Some("rax_lo"),
        Some("rax_lo2"),
        None,
        None,
    ];
    assert!(ordinary.names().eq(expected));
    assert!(scoped.names().eq(expected));
    assert!(plain.names().all(|n| n.is_none()));
    assert!(ordinary.same_operations(&scoped));
    assert!(plain.same_operations(&ordinary));

    // The name table belongs to the graph and survives a change of writer.
    ordinary.with_entry(|w| {
        let x = w.arg();
        let previous = w.admit(saved).unwrap();
        let _collision = w.int_add_named(previous, x, "sum");
        let _empty = w.int_mul_named(x, x, "");
    });
    assert!(
        ordinary
            .names()
            .eq(expected.into_iter().chain([Some("sum3"), None]))
    );
    println!("Paired calls matched across builders, folds and separate visits");
}
