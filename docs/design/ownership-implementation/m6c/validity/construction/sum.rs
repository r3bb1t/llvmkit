//! Structural subset of IRBuilder.h::CreateAdd, CreateRet and Verifier::visitBasicBlock.
//! Only the signature i64(i64,i64), fresh local names and the label entry.
#![forbid(unsafe_code)]
use std::{marker::PhantomData, mem};

mod ir {
    use super::*;
    type Exact<T> = PhantomData<fn(T) -> T>;
    pub struct First;
    pub struct Next<F>(PhantomData<F>);
    pub struct Value<'id, F, T> {
        operand: Operand,
        owner: Exact<(&'id (), F, T)>,
    }
    impl<F, T> Copy for Value<'_, F, T> {}
    impl<F, T> Clone for Value<'_, F, T> {
        fn clone(&self) -> Self {
            *self
        }
    }
    type I<'id, F> = Value<'id, F, i64>;
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Operand {
        X,
        Y,
        Number(i64),
        Local(usize),
    }
    impl Operand {
        fn show(self) -> String {
            match self {
                Self::X => "%x".into(),
                Self::Y => "%y".into(),
                Self::Number(n) => n.to_string(),
                Self::Local(n) => format!("%v{n}"),
            }
        }
    }
    #[derive(Default)]
    struct Prefix {
        name: String,
        entry: String,
        adds: Vec<(Operand, Operand)>,
    }
    struct Definition {
        prefix: Prefix,
        returned: Operand,
    }
    #[derive(Default)]
    pub struct Storage {
        done: Vec<Definition>,
        active: Prefix,
    }
    pub type Archive = Vec<Storage>;
    struct Cursor<'a, 'id, F> {
        graph: &'a mut Storage,
        owner: Exact<(&'id (), F)>,
    }
    pub struct Ready<'a, 'id, F>(Cursor<'a, 'id, F>);
    pub struct Function<'a, 'id, F>(Cursor<'a, 'id, F>);
    pub struct Entry<'a, 'id, F>(Cursor<'a, 'id, F>);
    pub fn ordinary<'a, 'id>(
        archive: &'a mut Archive,
        _key: generativity::Guard<'id>,
    ) -> Ready<'a, 'id, First> {
        Ready(Cursor {
            graph: archive.push_mut(Storage::default()),
            owner: PhantomData,
        })
    }
    pub fn scope<R>(
        archive: &mut Archive,
        run: impl for<'id> FnOnce(Ready<'_, 'id, First>) -> R,
    ) -> R {
        run(Ready(Cursor {
            graph: archive.push_mut(Storage::default()),
            owner: PhantomData,
        }))
    }
    pub(super) trait Signature {}
    impl Signature for (i64, (i64, i64)) {}
    impl Storage {
        pub fn inspect(&self) -> (usize, &str, usize) {
            (self.done.len(), &self.active.name, self.active.adds.len())
        }
    }
    impl<'a, 'id, F> Ready<'a, 'id, F> {
        pub(super) fn add_function<R, P>(self, name: &str) -> Function<'a, 'id, F>
        where
            (R, P): Signature,
        {
            let unique = if self.0.graph.done.is_empty() {
                name.to_string()
            } else {
                format!("{}_{}", name, self.0.graph.done.len())
            };
            self.0.graph.active.name = unique;
            Function(self.0)
        }
        pub fn emit(&self, case: &str) {
            println!("; case {case}");
            for def in &self.0.graph.done {
                let p = &def.prefix;
                println!("define i64 @{}(i64 %x, i64 %y) {{\n{}:", p.name, p.entry);
                for (n, (x, y)) in p.adds.iter().enumerate() {
                    println!("  %v{n} = add i64 {}, {}", x.show(), y.show());
                }
                println!("  ret i64 {}\n}}", def.returned.show());
            }
        }
    }
    impl<'a, 'id, F> Function<'a, 'id, F> {
        pub fn params(&self) -> (I<'id, F>, I<'id, F>) {
            (value(Operand::X), value(Operand::Y))
        }
        pub fn append_block(self, name: &str) -> Entry<'a, 'id, F> {
            self.0.graph.active.entry = name.into();
            Entry(self.0)
        }
    }
    fn value<'id, F>(operand: Operand) -> I<'id, F> {
        Value {
            operand,
            owner: PhantomData,
        }
    }
    impl<'a, 'id, F> Entry<'a, 'id, F> {
        pub fn int_add(&mut self, x: I<'id, F>, y: I<'id, F>) -> I<'id, F> {
            match (x.operand, y.operand) {
                (Operand::Number(a), Operand::Number(b)) => {
                    value(Operand::Number(a.wrapping_add(b)))
                }
                (Operand::Number(0), _) => y,
                (_, Operand::Number(0)) => x,
                pair => {
                    let ops = &mut self.0.graph.active.adds;
                    let n = ops.len();
                    ops.push(pair);
                    value(Operand::Local(n))
                }
            }
        }
        pub fn constant(&self, n: i64) -> I<'id, F> {
            value(Operand::Number(n))
        }
        pub fn len(&self) -> usize {
            self.0.graph.active.adds.len()
        }
        pub fn with<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R {
            run(self)
        }
        pub fn ret(self, operand: I<'id, F>) -> Ready<'a, 'id, Next<F>> {
            let graph = self.0.graph;
            graph.done.reserve(1);
            let prefix = mem::take(&mut graph.active);
            graph.done.push(Definition {
                prefix,
                returned: operand.operand,
            });
            Ready(Cursor {
                graph,
                owner: PhantomData,
            })
        }
    }
}
use ir::*;

fn helper<'m, F>(
    entry: &mut Entry<'_, 'm, F>,
    x: Value<'m, F, i64>,
    y: Value<'m, F, i64>,
) -> Value<'m, F, i64> {
    entry.int_add(x, y)
}
fn straight<'a, 'm>(module: Ready<'a, 'm, First>) -> Ready<'a, 'm, Next<First>> {
    let function = module.add_function::<i64, (i64, i64)>("sum");
    let (x, y) = function.params();
    let mut entry = function.append_block("entry");
    let sum = entry.int_add(x, y);
    #[cfg(width)]
    let sum: Value<'m, First, i32> = sum;
    #[cfg(premature)]
    entry.emit("bad");
    let module = entry.ret(sum);
    #[cfg(after)]
    entry.int_add(x, y);
    #[cfg(twice)]
    entry.ret(sum);
    #[cfg(previous)]
    {
        let other = module
            .add_function::<i64, (i64, i64)>("other")
            .append_block("entry");
        other.ret(sum);
    }
    module
}
fn abandon(module: Ready<'_, '_, First>, forget: bool) {
    let function = module.add_function::<i64, (i64, i64)>("kept");
    let (x, y) = function.params();
    let mut entry = function.append_block("entry");
    let _ = entry.int_add(x, y);
    if forget {
        mem::forget(entry)
    }
}
fn main() {
    let mut archive = Archive::new();
    generativity::make_guard!(a);
    let module = ordinary(&mut archive, a);
    let ready = straight(module);
    ready.emit("one");
    let function = ready.add_function::<i64, (i64, i64)>("again");
    let (x, y) = function.params();
    let mut entry = function.append_block("entry");
    let mut saved = std::collections::BTreeMap::new();
    saved.insert(7, helper(&mut entry, x, y));
    let v = entry.with(|b| helper(b, saved[&7], b.constant(0)));
    assert_eq!(entry.len(), 1);
    entry.ret(v).emit("two");
    scope(&mut archive, |m| straight(m).emit("scoped"));
    for forget in [false, true] {
        scope(&mut archive, |m| abandon(m, forget));
    }
    for item in &archive[2..] {
        assert_eq!(item.inspect(), (0, "kept", 1));
    }
    #[cfg(escape)]
    let _v = scope(&mut archive, |m| {
        m.add_function::<i64, (i64, i64)>("f").params().0
    });
    #[cfg(foreign)]
    {
        let mut second = Archive::new();
        generativity::make_guard!(b);
        generativity::make_guard!(c);
        let x = ordinary(&mut archive, b)
            .add_function::<i64, (i64, i64)>("f")
            .params()
            .0;
        ordinary(&mut second, c)
            .add_function::<i64, (i64, i64)>("g")
            .append_block("entry")
            .ret(x);
    }
}
