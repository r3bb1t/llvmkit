//! An application owns its input program and supplies arithmetic.
#![forbid(unsafe_code)]
use emission::*;
use std::panic::{AssertUnwindSafe, catch_unwind};

trait Math {
    type Word: Copy;
    fn add(&mut self, x: Self::Word, y: Self::Word) -> Self::Word;
    fn scale(&mut self, x: Self::Word, k: i64) -> Self::Word;
}
struct Native;
impl Math for Native {
    type Word = i64;
    fn add(&mut self, x: i64, y: i64) -> i64 {
        x.wrapping_add(y)
    }
    fn scale(&mut self, x: i64, k: i64) -> i64 {
        x.wrapping_mul(k)
    }
}
impl<'v, C> Math for Block<'v, C> {
    type Word = Int<'v>;
    fn add(&mut self, x: Int<'v>, y: Int<'v>) -> Int<'v> {
        self.int_add(x, y)
    }
    fn scale(&mut self, x: Int<'v>, k: i64) -> Int<'v> {
        self.int_mul(x, k)
    }
}
struct State<T> {
    total: T,
    increment: T,
}
impl<T: Copy> State<T> {
    fn current(&self) -> T {
        self.total
    }
    fn update(&mut self, x: T) {
        self.total = x
    }
}
fn step<M: Math>(m: &mut M, state: &mut State<M::Word>, factor: i64) {
    let value = m.add(state.current(), state.increment);
    let next = m.scale(value, factor);
    state.update(next);
}
struct Program(Vec<i64>);
impl Program {
    fn evaluate<M: Math>(&self, m: &mut M, x: M::Word, y: M::Word) -> M::Word {
        let mut state = State {
            total: x,
            increment: y,
        };
        for &factor in &self.0 {
            step(m, &mut state, factor)
        }
        state.current()
    }
}
fn build_function(module: ModuleBuilder<'_>, d: Declaration) -> ModuleBuilder<'_> {
    let program = if d.0.is_multiple_of(2) {
        Program(vec![2, 3])
    } else {
        Program(vec![5])
    };
    module.define(d, |f| {
        let mut entry = f.append_block();
        let (x, y, _) = entry.params();
        let a = program.evaluate(&mut entry, x, y);
        let b = entry.int_mul(a, 2i64);
        let c = entry.int_add(a, b);
        entry.ret(c)
    })
}
fn interrupt<C>(mut b: Block<'_, C>) -> C {
    let (x, y, _) = b.params();
    b.int_add(x, y);
    panic!("injected application failure after a complete instruction")
}
fn main() {
    assert_eq!(Program(vec![2, 3]).evaluate(&mut Native, 1, 2), 24);
    let mut storage = Storage::default();
    let mut module = storage.module().unwrap();
    let n = std::env::args().nth(1).map_or(4, |s| s.parse().unwrap());
    let declarations = (0..n).map(Declaration);
    for d in declarations {
        module = build_function(module, d);
    }
    let ir = module.ir();
    assert_eq!(ir.matches("ret i64").count(), n as usize);
    println!("; case application\n{ir}");

    let mut abandoned = Storage::default();
    let failed = catch_unwind(AssertUnwindSafe(|| {
        abandoned
            .module()
            .unwrap()
            .define(Declaration(0), |f| interrupt(f.append_block()));
    }));
    assert!(failed.is_err());
    assert_eq!(abandoned.active_len(), 1);
    assert!(abandoned.module().is_err());
}
