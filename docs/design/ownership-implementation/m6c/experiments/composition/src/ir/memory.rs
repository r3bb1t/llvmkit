//! Closed trial for pairs of i32 and i64 in address space zero.
//! The Rust schema describes IR. No Rust struct layout is consulted.
use super::*;
use llvmkit_ir::{FieldOf, FieldSelector, StructFieldAt, StructSchema};
use std::{
    any::TypeId,
    collections::BTreeMap,
    fmt::{self, Display, Formatter},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Pointer<'f>(usize, Exact<&'f ()>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Alignment {
    Four,
    Eight,
}
impl Alignment {
    fn bytes(self) -> u8 {
        match self {
            Self::Four => 4,
            Self::Eight => 8,
        }
    }
}

pub struct AddressId<'f, T, const AS: u32 = 0>(Pointer<'f>, Exact<T>);
pub struct Address<'f, T, P, const AS: u32 = 0> {
    id: AddressId<'f, T, AS>,
    align: Alignment,
    site: PhantomData<fn() -> P>,
}
// Only the aggregate needs its identified LLVM type for the next GEP.
pub struct StructAddress<'f, S, P> {
    address: Address<'f, S, P>,
    ty: usize,
}
impl<S, P> Copy for StructAddress<'_, S, P> {}
impl<S, P> Clone for StructAddress<'_, S, P> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<'f, S, P> StructAddress<'f, S, P> {
    pub fn id(self) -> AddressId<'f, S> {
        self.address.id()
    }
}
impl<T, const AS: u32> Copy for AddressId<'_, T, AS> {}
impl<T, const AS: u32> Clone for AddressId<'_, T, AS> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, const AS: u32> PartialEq for AddressId<'_, T, AS> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<T, const AS: u32> Eq for AddressId<'_, T, AS> {}
impl<T, P, const AS: u32> Copy for Address<'_, T, P, AS> {}
impl<T, P, const AS: u32> Clone for Address<'_, T, P, AS> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<'f, T, P, const AS: u32> Address<'f, T, P, AS> {
    pub fn id(self) -> AddressId<'f, T, AS> {
        self.id
    }
    pub fn alignment(self) -> u8 {
        self.align.bytes()
    }
}

pub enum Field<'f, P> {
    I32(Address<'f, i32, P>),
    I64(Address<'f, i64, P>),
}

// Keep direction and the equality of the access and value types in storage.
#[derive(Clone, Copy)]
enum Action<'f, T> {
    Load(Id<'f, T>),
    Store(Id<'f, T>),
}
#[derive(Clone, Copy)]
pub struct Transfer<'f, T> {
    address: AddressId<'f, T>,
    align: Alignment,
    action: Action<'f, T>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Width {
    I32,
    I64,
}
impl Width {
    fn ir(self) -> &'static str {
        match self {
            Self::I32 => "i32",
            Self::I64 => "i64",
        }
    }
}

mod closed {
    use super::*;
    pub trait Operand<'f, T, P> {}
    impl<'f, T, P> Operand<'f, T, P> for Value<'f, T, P> {}
    impl<P> Operand<'_, i32, P> for i32 {}
    impl<P> Operand<'_, i64, P> for i64 {}

    pub trait Kind: Copy {
        const WIDTH: Width;
        fn access(t: Transfer<'_, Self>) -> Op<'_>;
        fn classify<P>(a: Address<'_, Self, P>) -> Field<'_, P>;
    }
    impl Kind for i32 {
        const WIDTH: Width = Width::I32;
        fn access(t: Transfer<'_, Self>) -> Op<'_> {
            Op(Event::I32(t))
        }
        fn classify<P>(a: Address<'_, Self, P>) -> Field<'_, P> {
            Field::I32(a)
        }
    }
    impl Kind for i64 {
        const WIDTH: Width = Width::I64;
        fn access(t: Transfer<'_, Self>) -> Op<'_> {
            Op(Event::I64(t))
        }
        fn classify<P>(a: Address<'_, Self, P>) -> Field<'_, P> {
            Field::I64(a)
        }
    }

    pub trait Pair {
        const WIDTHS: (Width, Width);
    }
    impl<A: Word, B: Word> Pair for (A, B) {
        const WIDTHS: (Width, Width) = (A::WIDTH, B::WIDTH);
    }
}
use closed::{Kind, Pair};

pub trait Word: Kind {}
impl Word for i32 {}
impl Word for i64 {}

pub trait Input<'f, T, P>: closed::Operand<'f, T, P> {
    fn operand(self, at: &Writer<'_, 'f, P>) -> Value<'f, T, P>;
}
impl<'f, T, P> Input<'f, T, P> for Value<'f, T, P> {
    fn operand(self, _: &Writer<'_, 'f, P>) -> Value<'f, T, P> {
        self
    }
}
impl<'f, P> Input<'f, i32, P> for i32 {
    fn operand(self, _: &Writer<'_, 'f, P>) -> Value<'f, i32, P> {
        Value(Id::new(Atom::Literal(self)), PhantomData)
    }
}
impl<'f, P> Input<'f, i64, P> for i64 {
    fn operand(self, at: &Writer<'_, 'f, P>) -> Value<'f, i64, P> {
        at.constant(self)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Shape {
    tag: TypeId,
    widths: (Width, Width),
    packed: bool,
}
impl Shape {
    fn of<S: StructSchema>() -> Self
    where
        S::Fields: Pair,
    {
        Self {
            tag: TypeId::of::<S>(),
            widths: S::Fields::WIDTHS,
            packed: S::PACKED,
        }
    }

    // Fixed test target. The two possible nonzero offsets are 4 and 8.
    fn projected(self, index: u32, base: Alignment) -> Alignment {
        if index == 0 {
            return base;
        }
        match self.widths {
            (Width::I32, Width::I32) => Alignment::Four,
            (Width::I32, Width::I64) if self.packed => Alignment::Four,
            _ => base,
        }
    }
}

#[derive(Clone, Copy)]
enum Event<'f> {
    Alloc(Pointer<'f>, usize, Shape),
    Gep(Pointer<'f>, usize, Pointer<'f>, u32),
    I32(Transfer<'f, i32>),
    I64(Transfer<'f, i64>),
}
#[derive(Clone, Copy)]
pub struct Op<'f>(Event<'f>);

impl Graph<'_> {
    // Use the first allocation slot as the printed type number.
    // The full key, never the printed schema name, determines sharing.
    fn schema(&self, shape: Shape) -> usize {
        self.0
            .iter()
            .find_map(|r| match r {
                Record::Memory(_, Op(Event::Alloc(_, n, seen))) if *seen == shape => Some(*n),
                _ => None,
            })
            .unwrap_or(self.0.len())
    }
    pub(super) fn memory_types(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for r in &self.0 {
            if let Record::Memory(_, Op(Event::Alloc(ptr, n, s))) = r
                && ptr.0 == *n
            {
                if first {
                    writeln!(f, "target datalayout = \"e-p:64:64-i32:32-i64:64\"")?;
                    first = false;
                }
                let (a, b) = s.widths;
                let (l, r) = if s.packed { ("<", ">") } else { ("", "") };
                writeln!(f, "%s{n} = type {l}{{ {}, {} }}{r}", a.ir(), b.ir())?;
            }
        }
        Ok(())
    }
}

impl<'f, P> Writer<'_, 'f, P> {
    fn publish(&mut self, op: Op<'f>) {
        self.graph.0.push(Record::Memory(self.place.0, op));
    }

    pub fn alloca<S: StructSchema>(&mut self) -> StructAddress<'f, S, P>
    where
        S::Fields: Pair,
    {
        let shape = Shape::of::<S>();
        let ty = self.graph.schema(shape);
        let ptr = Pointer(self.graph.0.len(), PhantomData);
        self.publish(Op(Event::Alloc(ptr, ty, shape)));
        StructAddress {
            address: Address {
                id: AddressId(ptr, PhantomData),
                align: Alignment::Eight,
                site: PhantomData,
            },
            ty,
        }
    }

    pub fn field_gep<S: StructSchema, const I: u32>(
        &mut self,
        base: StructAddress<'f, S, P>,
        selector: FieldSelector<S, I>,
    ) -> Address<'f, FieldOf<S, I>, P>
    where
        S::Fields: Pair + StructFieldAt<I>,
        FieldOf<S, I>: Word,
    {
        let shape = Shape::of::<S>();
        let ptr = Pointer(self.graph.0.len(), PhantomData);
        let index = selector.index();
        self.publish(Op(Event::Gep(ptr, base.ty, base.id().0, index)));
        Address {
            id: AddressId(ptr, PhantomData),
            align: shape.projected(index, base.address.align),
            site: PhantomData,
        }
    }

    // A runtime index selects a real static projection. A miss emits nothing.
    pub fn field_at<S: StructSchema>(
        &mut self,
        base: StructAddress<'f, S, P>,
        index: u32,
    ) -> Option<Field<'f, P>>
    where
        S::Fields: Pair + StructFieldAt<0> + StructFieldAt<1>,
        FieldOf<S, 0>: Word,
        FieldOf<S, 1>: Word,
    {
        match index {
            0 => Some(Kind::classify(
                self.field_gep(base, FieldSelector::<S, 0>::at()),
            )),
            1 => Some(Kind::classify(
                self.field_gep(base, FieldSelector::<S, 1>::at()),
            )),
            _ => None,
        }
    }

    pub fn load<T: Word>(&mut self, addr: Address<'f, T, P>) -> Value<'f, T, P> {
        let out = Id::new(Atom::Local(self.graph.0.len()));
        self.publish(T::access(Transfer {
            address: addr.id,
            align: addr.align,
            action: Action::Load(out),
        }));
        Value(out, PhantomData)
    }

    pub fn store<T: Word>(&mut self, value: impl Input<'f, T, P>, addr: Address<'f, T, P>) {
        self.publish(T::access(Transfer {
            address: addr.id,
            align: addr.align,
            action: Action::Store(value.operand(self).id()),
        }));
    }
}

impl<'f> Op<'f> {
    pub(super) fn rewrite(&mut self, replace: impl FnOnce(&mut Int<'f>)) {
        if let Event::I64(Transfer {
            action: Action::Store(v),
            ..
        }) = &mut self.0
        {
            replace(v);
        }
    }
}

impl<T: Word + Display> Display for Transfer<'_, T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let ty = T::WIDTH.ir();
        match self.action {
            Action::Load(v) => write!(f, "{v} = load {ty}")?,
            Action::Store(v) => write!(f, "store {ty} {v}")?,
        }
        write!(
            f,
            ", ptr %v{}, align {}",
            self.address.0.0,
            self.align.bytes()
        )
    }
}
impl Display for Op<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self.0 {
            Event::Alloc(p, n, _) => write!(f, "%v{} = alloca %s{n}, align 8", p.0),
            Event::Gep(p, n, base, i) => write!(
                f,
                "%v{} = getelementptr %s{n}, ptr %v{}, i32 0, i32 {i}",
                p.0, base.0
            ),
            Event::I32(t) => t.fmt(f),
            Event::I64(t) => t.fmt(f),
        }
    }
}

// Compare source results using logical fields. This is intentionally
// independent of byte layout, which has its own printed-IR checks.
#[derive(Default)]
pub(super) struct Machine {
    addresses: BTreeMap<usize, (usize, u32)>,
    fields: BTreeMap<(usize, u32), i64>,
}
impl Machine {
    pub(super) fn step(
        &mut self,
        op: Op<'_>,
        values: &mut BTreeMap<usize, i64>,
        arg: i64,
    ) -> Option<()> {
        match op.0 {
            Event::Alloc(..) => {}
            Event::Gep(p, _, base, i) => {
                self.addresses.insert(p.0, (base.0, i));
            }
            Event::I32(t) => self.transfer(t, values, arg)?,
            Event::I64(t) => self.transfer(t, values, arg)?,
        }
        Some(())
    }
    fn transfer<T: Copy + Into<i64>>(
        &mut self,
        t: Transfer<'_, T>,
        values: &mut BTreeMap<usize, i64>,
        arg: i64,
    ) -> Option<()> {
        let field = *self.addresses.get(&t.address.0.0)?;
        match t.action {
            Action::Load(Id(Atom::Local(n), _)) => {
                values.insert(n, *self.fields.get(&field)?);
            }
            Action::Load(_) => return None,
            Action::Store(v) => {
                let x = match v.0 {
                    Atom::Argument => arg,
                    Atom::Local(n) => *values.get(&n)?,
                    Atom::Literal(x) => x.into(),
                };
                self.fields.insert(field, x);
            }
        }
        Some(())
    }
}
