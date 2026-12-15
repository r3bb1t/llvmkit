#!/usr/bin/env bash
# Isolated shape and borrowing probes. These do not build or change llvmkit.
set -euo pipefail

probe_dir=$(mktemp -d)
trap 'rm -rf -- "$probe_dir"' EXIT
cd "$probe_dir"
rust=(rustc +1.96.0 --edition 2024)

cat > model.rs <<'RUST'
#![forbid(unsafe_code)]

use core::any::TypeId;
use core::{fmt, marker::PhantomData};
use std::sync::{Arc, Weak};

pub struct Atom(u8);
#[derive(Default)]
pub struct Types;
impl Types {
    pub fn i64(&self) -> Atom { Atom(64) }
}
enum Op { Alloca, Field, Load, Add(u8), Store }

#[derive(Default)]
pub struct Module {
    types: Types,
    graph: Vec<Op>,
}
pub struct Writer<'m> {
    types: &'m Types,
    graph: &'m mut Vec<Op>,
}
pub struct Read<'r>(&'r [Op]);
impl Read<'_> {
    pub fn count(&self) -> usize { self.0.len() }
}
impl fmt::Display for Read<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} instructions", self.count())
    }
}
impl Module {
    pub fn writer(&mut self) -> Writer<'_> {
        Writer { types: &self.types, graph: &mut self.graph }
    }
}
impl<'m> Writer<'m> {
    pub fn types(&self) -> &'m Types { self.types }
    pub fn read(&self) -> Read<'_> { Read(self.graph.as_slice()) }
    pub fn with_entry<T>(&mut self, f: impl for<'p> FnOnce(&mut Emit<'_, 'p>) -> T) -> T {
        f(&mut Emit { graph: self.graph, point: PhantomData })
    }
}

mod sealed {
    pub trait Layout: 'static {}
    pub trait Fields: 'static {}
}
pub trait Layout: sealed::Layout {}
impl sealed::Layout for i32 {}
impl sealed::Layout for i64 {}
impl Layout for i32 {}
impl Layout for i64 {}
pub trait Fields: sealed::Fields {}
impl<A: Layout, B: Layout> sealed::Fields for (A, B) {}
impl<A: Layout, B: Layout> Fields for (A, B) {}
pub trait Declaration: 'static {
    type Fields: Fields;
}
pub fn schema_id<R: Declaration>() -> TypeId { TypeId::of::<(R, R::Fields)>() }
pub struct Second<R>(PhantomData<fn(R) -> R>);
impl<R: Declaration> Second<R> {
    pub const FIELD: Self = Self(PhantomData);
}

type Point<'p> = PhantomData<fn(&'p ()) -> &'p ()>;
pub struct Local<'p, T>(Point<'p>, PhantomData<fn(T) -> T>);
pub struct Address<'p, T>(Point<'p>, PhantomData<fn(T) -> T>);
pub struct Emit<'e, 'p> {
    graph: &'e mut Vec<Op>,
    point: Point<'p>,
}
impl<'p> Emit<'_, 'p> {
    pub fn alloca<R: Declaration>(&mut self) -> Address<'p, R> {
        self.graph.push(Op::Alloca);
        Address(PhantomData, PhantomData)
    }

    pub fn field_gep<R, A: Layout, F: Layout>(
        &mut self,
        _: Address<'p, R>,
        _: Second<R>,
    ) -> Address<'p, F>
    where R: Declaration<Fields = (A, F)>,
    {
        self.graph.push(Op::Field);
        Address(PhantomData, PhantomData)
    }

    pub fn load<T: Layout>(&mut self, _: &Address<'p, T>) -> Local<'p, T> {
        self.graph.push(Op::Load);
        Local(PhantomData, PhantomData)
    }

    pub fn add(&mut self, _: Local<'p, i64>, _: i64, ty: Atom) -> Local<'p, i64> {
        self.graph.push(Op::Add(ty.0));
        Local(PhantomData, PhantomData)
    }

    pub fn store<T: Layout>(&mut self, _: &Address<'p, T>, _: Local<'p, T>) {
        self.graph.push(Op::Store);
    }

    pub fn store_initial(&mut self, _: &Address<'p, i64>, _: i64) {
        self.graph.push(Op::Store);
    }

    pub fn count(&self) -> usize { self.graph.len() }
    pub fn last_add_width(&self) -> Option<u8> {
        self.graph.iter().rev().find_map(|op| match op {
            Op::Add(width) => Some(*width),
            _ => None,
        })
    }
}

// An ordinary invariant borrow can unify across independently borrowed owners.
pub struct WeakOwner;
pub struct WeakPoint<'p>(Point<'p>);
impl WeakOwner {
    pub fn point(&mut self) -> WeakPoint<'_> { WeakPoint(PhantomData) }
}
impl<'p> WeakPoint<'p> {
    pub fn accept_same_type(&self, _: &Self) {}
}

// One allocation only when an epoch is materialized by an owned observation.
#[derive(Default)]
pub struct Epoch(Option<Arc<()>>);
impl Epoch {
    pub fn observe(&mut self) -> Weak<()> {
        Arc::downgrade(self.0.get_or_insert_with(|| Arc::new(())))
    }
    pub fn invalidate(&mut self) { self.0 = None; }
    pub fn matches(&self, premise: &Weak<()>) -> bool {
        self.0.as_ref().is_some_and(|current| {
            premise.as_ptr() == Arc::as_ptr(current)
        })
    }
}
RUST
"${rust[@]}" -D warnings --crate-type rlib --crate-name model model.rs

cat > good.rs <<'RUST'
use model::{Declaration, Epoch, Module, Second, WeakOwner, schema_id};

struct Record;
impl Declaration for Record { type Fields = (i32, i64); }
struct OtherRecord;
impl Declaration for OtherRecord { type Fields = (i32, i64); }

fn main() {
    let iterations = std::env::args().nth(1).unwrap().parse::<usize>().unwrap();
    let mut module = Module::default();
    let mut writer = module.writer();
    let types = writer.types();
    writer.with_entry(|emit| {
        let record = emit.alloca::<Record>();
        let offset = emit.field_gep(record, Second::<Record>::FIELD);
        emit.store_initial(&offset, 0i64);
        for n in 0..iterations {
            let old = emit.load(&offset);
            let next = emit.add(old, 4i64, types.i64());
            emit.store(&offset, next);
            assert_eq!(emit.count(), 3 + (n + 1) * 3);
            assert_eq!(emit.last_add_width(), Some(64));
        }
    });
    let count = writer.read().count();
    assert_eq!(count, 3 + iterations * 3);
    assert_ne!(schema_id::<Record>(), schema_id::<OtherRecord>());

    let mut left = WeakOwner;
    let mut right = WeakOwner;
    let a = left.point();
    let b = right.point();
    b.accept_same_type(&a);

    let mut epoch = Epoch::default();
    epoch.invalidate();
    let original = epoch.observe();
    let same = epoch.observe();
    assert!(epoch.matches(&original) && same.ptr_eq(&original));
    epoch.invalidate();
    assert!(!epoch.matches(&original) && original.strong_count() == 0);
    let next = epoch.observe();
    assert!(epoch.matches(&next) && !epoch.matches(&original));
    assert!(!next.ptr_eq(&original));
}
RUST
"${rust[@]}" -D warnings --extern model=libmodel.rlib good.rs
./good 0
./good 9
printf '%s\n' 'PASS: fresh writer, external declaration, immediate loop, epoch expiry.'
printf '%s\n' 'PASS control: an invariant ordinary lifetime can unify across owners.'

reject() {
    local sample=$1 diagnostic=$2
    if "${rust[@]}" --emit=metadata --extern model=libmodel.rlib "$sample.rs" > "$sample.log" 2>&1; then
        printf 'unexpected compilation success: %s\n' "$sample" >&2
        exit 1
    fi
    if ! grep -F -- "$diagnostic" "$sample.log" >/dev/null; then
        cat -- "$sample.log" >&2
        exit 1
    fi
    printf 'REJECT: %s\n' "$sample"
}

cat > observer.rs <<'RUST'
use model::Module;
fn main() {
    let mut module = Module::default();
    let mut writer = module.writer();
    let view = writer.read();
    writer.with_entry(|_| {});
    println!("{}", view.count());
}
RUST
reject observer E0502

cat > sink.rs <<'RUST'
use model::Module;
use std::fmt::{self, Write};
struct Sink<F>(F);
impl<F: FnMut()> Write for Sink<F> {
    fn write_str(&mut self, _: &str) -> fmt::Result { (self.0)(); Ok(()) }
}
fn main() {
    let mut module = Module::default();
    let mut writer = module.writer();
    let view = writer.read();
    let mut sink = Sink(|| writer.with_entry(|_| {}));
    write!(sink, "{view}").unwrap();
}
RUST
reject sink E0502

cat > escape.rs <<'RUST'
use model::{Declaration, Module};
struct Record;
impl Declaration for Record { type Fields = (i32, i64); }
fn main() {
    let mut module = Module::default();
    let mut writer = module.writer();
    let _address = writer.with_entry(|emit| emit.alloca::<Record>());
}
RUST
reject escape 'lifetime may not live long enough'

cat > cross_point.rs <<'RUST'
use model::{Declaration, Module, Second};
struct Record;
impl Declaration for Record { type Fields = (i32, i64); }
fn main() {
    let mut left = Module::default();
    let mut right = Module::default();
    left.writer().with_entry(|a| {
        let record = a.alloca::<Record>();
        let field = a.field_gep(record, Second::<Record>::FIELD);
        right.writer().with_entry(|b| b.store_initial(&field, 0));
    });
}
RUST
reject cross_point E0521

cat > forge_layout.rs <<'RUST'
use model::{Declaration, Layout};
struct Forged;
impl Layout for Forged {}
struct Record;
impl Declaration for Record { type Fields = (i32, Forged); }
fn main() {}
RUST
reject forge_layout sealed::Layout

cat > wrong_field.rs <<'RUST'
use model::{Declaration, Module, Second};
struct A;
struct B;
impl Declaration for A { type Fields = (i32, i64); }
impl Declaration for B { type Fields = (i32, i64); }
fn main() {
    Module::default().writer().with_entry(|emit| {
        let record = emit.alloca::<A>();
        let _wrong = emit.field_gep(record, Second::<B>::FIELD);
    });
}
RUST
reject wrong_field E0308
