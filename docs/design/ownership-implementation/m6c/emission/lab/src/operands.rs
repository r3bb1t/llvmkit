use super::*;
use std::{fmt, marker::PhantomData};
#[derive(Debug, Copy, Clone)]
pub(crate) enum Raw {
    X,
    Y,
    Condition,
    Incoming,
    Number(i64),
    Double(f64),
    Poison,
    Named(&'static str, &'static str, usize),
    Local(&'static str, usize),
}
impl fmt::Display for Raw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::X => write!(f, "%x"),
            Self::Y => write!(f, "%y"),
            Self::Condition => write!(f, "%cond"),
            Self::Incoming => write!(f, "%input"),
            Self::Double(n) => write!(f, "0x{:016X}", n.to_bits()),
            Self::Poison => write!(f, "poison"),
            Self::Named(label, p, n) => {
                write!(f, "%\"{p}.{n}.")?;
                for c in label.bytes() {
                    write!(f, "\\{c:02X}")?;
                }
                write!(f, "\"")
            }
            Self::Number(n) => write!(f, "{n}"),
            Self::Local(p, n) => write!(f, "%{p}v{n}"),
        }
    }
}
#[derive(Debug, Copy, Clone)]
pub struct Value<'id, T> {
    pub(crate) raw: Raw,
    owner: PhantomData<fn(&'id (), T) -> (&'id (), T)>,
}
pub type Int<'id, W = i64> = Value<'id, W>;
impl<T> Value<'_, T> {
    pub(crate) fn from_raw(raw: Raw) -> Self {
        Self {
            raw,
            owner: PhantomData,
        }
    }
}
impl<'id, C> Block<'id, C> {
    pub(crate) fn instruction<T>(&mut self, text: String) -> Value<'id, T> {
        let b = self.body();
        let v = Raw::Local(b.prefix, b.operations.len());
        b.operations.push(format!("{v} = {text}"));
        Value::from_raw(v)
    }
    fn named<T>(&mut self, text: String, name: &'static str) -> Value<'id, T> {
        let b = self.body();
        let v = Raw::Named(name, b.prefix, b.operations.len());
        b.operations.push(format!("{v} = {text}"));
        Value::from_raw(v)
    }
    pub fn poison<T: Shape>(&self) -> Value<'id, T> {
        T::llvm();
        Value::from_raw(Raw::Poison)
    }
    pub fn int_value(&self, n: i64) -> Int<'id> {
        n.operand()
    }
}
mod closed {
    pub trait Shape {}
    pub trait Input {}
    pub trait Test<T> {}
}
pub trait Shape: closed::Shape + Copy {
    type Mask: Integer + Condition<Self>;
    fn llvm() -> String;
}
pub trait Integer: Shape {}
pub trait Floating: Shape {}
pub trait Scalar: Shape<Mask = bool> {}
pub trait Count: Copy + llvmkit_ir::VecLen {
    fn count() -> String;
}
impl<const N: u32> Count for Len<N> {
    fn count() -> String {
        const { assert!(N > 0) };
        N.to_string()
    }
}
impl<const N: u32> Count for ScalableLen<N> {
    fn count() -> String {
        const { assert!(N > 0) };
        format!("vscale x {N}")
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Vector<T, L>(PhantomData<fn(T, L) -> (T, L)>);
impl<T: Scalar, L: Count> closed::Shape for Vector<T, L> {}
impl<T: Scalar, L: Count> Shape for Vector<T, L> {
    type Mask = Vector<bool, L>;
    fn llvm() -> String {
        format!("<{} x {}>", L::count(), T::llvm())
    }
}
impl<T: Scalar + Integer, L: Count> Integer for Vector<T, L> {}
impl<T: Scalar + Floating, L: Count> Floating for Vector<T, L> {}

pub trait Operand<'id, T>: closed::Input {
    fn operand(self) -> Value<'id, T>;
}
impl<T> closed::Input for Value<'_, T> {}
impl<'id, T> Operand<'id, T> for Value<'id, T> {
    fn operand(self) -> Self {
        self
    }
}
macro_rules! integer {
    ($($t:ty),+) => {$(
        impl closed::Shape for $t {}
        impl Shape for $t{
            type Mask=bool;
            fn llvm()->String{format!("i{}",<$t as StaticIntWidth>::STATIC_BITS)}
        }
        impl Integer for $t{}
        impl Scalar for $t{}
        impl closed::Input for $t {}
        impl<'id> Operand<'id,$t> for $t {
            fn operand(self)->Int<'id,$t>{ Value::from_raw(Raw::Number(i64::from(self))) }
        }
    )+}
}
integer!(bool, i8, i16, i32, i64);
impl<const N: u32> closed::Shape for Width<N> {}
impl<const N: u32> Shape for Width<N> {
    type Mask = bool;
    fn llvm() -> String {
        const { assert!(N >= llvmkit_ir::MIN_INT_BITS && N <= llvmkit_ir::MAX_INT_BITS) };
        format!("i{N}")
    }
}
impl<const N: u32> Integer for Width<N> {}
impl<const N: u32> Scalar for Width<N> {}
impl closed::Shape for f64 {}
impl Shape for f64 {
    type Mask = bool;
    fn llvm() -> String {
        const { assert!(<f64 as StaticFloatKind>::STATIC_BITS == 64) };
        "double".into()
    }
}
impl Scalar for f64 {}
impl Floating for f64 {}
impl closed::Input for f64 {}
impl<'id> Operand<'id, f64> for f64 {
    fn operand(self) -> Value<'id, f64> {
        Value::from_raw(Raw::Double(self))
    }
}
impl<T: Shape> closed::Test<T> for bool {}
impl<T: Scalar, L: Count> closed::Test<Vector<T, L>> for Vector<bool, L> {}
pub trait Condition<T: Shape>: Integer + closed::Test<T> {}
impl<T: Shape> Condition<T> for bool {}
impl<T: Scalar, L: Count> Condition<Vector<T, L>> for Vector<bool, L> {}

#[derive(Default)]
pub struct AddOptions {
    signed: bool,
    name: Option<&'static str>,
}
impl AddOptions {
    pub fn nsw(mut self) -> Self {
        self.signed = true;
        self
    }
    pub fn named(mut self, s: &'static str) -> Self {
        self.name = Some(s);
        self
    }
}
pub struct Add<'id, T>(Value<'id, T>);
impl<'id, T> Add<'id, T> {
    pub fn result(self) -> Value<'id, T> {
        self.0
    }
}
pub enum Emission<I, V> {
    Inserted(I),
    Reused(V),
}
impl<'id, T> Emission<Add<'id, T>, Value<'id, T>> {
    pub fn value(self) -> Value<'id, T> {
        match self {
            Self::Inserted(a) => a.result(),
            Self::Reused(v) => v,
        }
    }
}
impl Int<'_, i64> {
    pub fn as_constant_int(self) -> Option<i64> {
        if let Raw::Number(n) = self.raw {
            Some(n)
        } else {
            None
        }
    }
}
impl<'id, C> Block<'id, C> {
    /// Add two integers with the same exact scalar or vector shape.
    pub fn int_add<T: Integer>(
        &mut self,
        x: impl Operand<'id, T>,
        y: impl Operand<'id, T>,
    ) -> Value<'id, T> {
        self.int_add_with(x, y, AddOptions::default()).value()
    }
    pub fn int_add_named<T: Integer>(
        &mut self,
        x: impl Operand<'id, T>,
        y: impl Operand<'id, T>,
        name: &'static str,
    ) -> Value<'id, T> {
        self.int_add_with(x, y, AddOptions::default().named(name))
            .value()
    }
    pub fn int_add_with<T: Integer>(
        &mut self,
        x: impl Operand<'id, T>,
        y: impl Operand<'id, T>,
        options: AddOptions,
    ) -> Emission<Add<'id, T>, Value<'id, T>> {
        let (x, y) = (x.operand().raw, y.operand().raw);
        if let (Raw::Number(a), Raw::Number(b)) = (x, y) {
            if T::llvm() == "i64" && (!options.signed || a.checked_add(b).is_some()) {
                return Emission::Reused(Value::from_raw(Raw::Number(a.wrapping_add(b))));
            }
        }
        let flags = if options.signed { " nsw" } else { "" };
        let text = format!("add{flags} {} {x}, {y}", T::llvm());
        Emission::Inserted(Add(match options.name {
            Some(name) => self.named(text, name),
            None => self.instruction(text),
        }))
    }
    pub fn int_mul<T: Integer>(
        &mut self,
        x: impl Operand<'id, T>,
        y: impl Operand<'id, T>,
    ) -> Value<'id, T> {
        let (x, y) = (x.operand().raw, y.operand().raw);
        if let (Raw::Number(a), Raw::Number(b)) = (x, y)
            && T::llvm() == "i64"
        {
            return Value::from_raw(Raw::Number(a.wrapping_mul(b)));
        }
        self.instruction(format!("mul {} {x}, {y}", T::llvm()))
    }
    pub fn icmp<T: Integer>(
        &mut self,
        p: IntPredicate,
        x: Value<'id, T>,
        y: impl Operand<'id, T>,
    ) -> Value<'id, T::Mask> {
        self.instruction(format!(
            "icmp {} {} {}, {}",
            p.as_str(),
            T::llvm(),
            x.raw,
            y.operand().raw
        ))
    }
    pub fn select<T: Shape, M: Condition<T>>(
        &mut self,
        c: Value<'id, M>,
        a: Value<'id, T>,
        b: Value<'id, T>,
    ) -> Value<'id, T> {
        self.instruction(format!(
            "select {} {}, {} {}, {} {}",
            M::llvm(),
            c.raw,
            T::llvm(),
            a.raw,
            T::llvm(),
            b.raw
        ))
    }
    pub fn fneg<T: Floating>(&mut self, x: Value<'id, T>) -> Value<'id, T> {
        self.instruction(format!("fneg {} {}", T::llvm(), x.raw))
    }
    pub fn float_add<T: Floating>(
        &mut self,
        x: Value<'id, T>,
        y: impl Operand<'id, T>,
    ) -> Value<'id, T> {
        self.instruction(format!("fadd {} {}, {}", T::llvm(), x.raw, y.operand().raw))
    }
    pub fn fcmp<T: Floating>(
        &mut self,
        p: FloatPredicate,
        x: Value<'id, T>,
        y: impl Operand<'id, T>,
    ) -> Value<'id, T::Mask> {
        self.instruction(format!(
            "fcmp {} {} {}, {}",
            p.as_str(),
            T::llvm(),
            x.raw,
            y.operand().raw
        ))
    }
    pub fn sitofp<F: Floating + Scalar>(
        &mut self,
        x: Value<'id, impl Integer + Scalar>,
    ) -> Value<'id, F> {
        self.instruction(format!("sitofp {} {} to {}", shape_of(x), x.raw, F::llvm()))
    }
    pub fn zext<D: Integer + Scalar + StaticIntWidth>(
        &mut self,
        x: Value<'id, impl Integer + Scalar + StaticIntWidth>,
    ) -> Value<'id, D> {
        fn check<D: StaticIntWidth, S: StaticIntWidth>(_: Value<'_, S>) {
            const {
                assert!(
                    D::STATIC_BITS > S::STATIC_BITS,
                    "zext requires a wider destination"
                )
            }
        }
        check::<D, _>(x);
        self.instruction(format!("zext {} {} to {}", shape_of(x), x.raw, D::llvm()))
    }
    pub fn trunc<D: Integer + Scalar + StaticIntWidth>(
        &mut self,
        x: Value<'id, impl Integer + Scalar + StaticIntWidth>,
    ) -> Value<'id, D> {
        fn check<D: StaticIntWidth, S: StaticIntWidth>(_: Value<'_, S>) {
            const {
                assert!(
                    D::STATIC_BITS < S::STATIC_BITS,
                    "trunc requires a narrower destination"
                )
            }
        }
        check::<D, _>(x);
        self.instruction(format!("trunc {} {} to {}", shape_of(x), x.raw, D::llvm()))
    }
    pub fn insert_element<T: Scalar, L: Count>(
        &mut self,
        v: Value<'id, Vector<T, L>>,
        x: Value<'id, T>,
        index: i32,
    ) -> Value<'id, Vector<T, L>> {
        self.instruction(format!(
            "insertelement {} {}, {} {}, i32 {index}",
            shape_of(v),
            v.raw,
            T::llvm(),
            x.raw
        ))
    }
    pub fn extract_element<T: Scalar, L: Count>(
        &mut self,
        v: Value<'id, Vector<T, L>>,
        index: i32,
    ) -> Value<'id, T> {
        self.instruction(format!(
            "extractelement {} {}, i32 {index}",
            shape_of(v),
            v.raw
        ))
    }
    pub fn shuffle_zero<T: Scalar, L: Count, N: Count>(
        &mut self,
        x: Value<'id, Vector<T, L>>,
        y: Value<'id, Vector<T, L>>,
        _: N,
    ) -> Value<'id, Vector<T, N>>
    where
        L: SameScale<N>,
    {
        self.instruction(format!(
            "shufflevector {} {}, {} {}, <{} x i32> zeroinitializer",
            shape_of(x),
            x.raw,
            shape_of(y),
            y.raw,
            N::count()
        ))
    }
}
pub trait SameScale<N: Count>: Count {}
impl<const N: u32, const M: u32> SameScale<Len<M>> for Len<N> {}
impl<const N: u32, const M: u32> SameScale<ScalableLen<M>> for ScalableLen<N> {}
fn shape_of<T: Shape>(_: Value<'_, T>) -> String {
    T::llvm()
}
