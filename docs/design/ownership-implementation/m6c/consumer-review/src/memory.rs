//! Pointer and aggregate experiments.
use super::*;

/// A pointer spelling carries an access choice and a separate LLVM space.
pub struct Ptr<T = Opaque, const A: u32 = 0>(Inv<T>);
pub struct Opaque;
pub struct Pointer<K, P, const A: u32 = 0>(pub(super) Source, Inv<(K, P)>);
pub struct PointerId<K, const A: u32>(Source, Inv<K>);
impl<K, P, const A: u32> Copy for Pointer<K, P, A> {}
impl<K, P, const A: u32> Clone for Pointer<K, P, A> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K, const A: u32> Copy for PointerId<K, A> {}
impl<K, const A: u32> Clone for PointerId<K, A> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Type, const A: u32> Type for Ptr<T, A> {
    type Key = Ptr<T::Key, A>;
}
impl<const A: u32> Type for Ptr<Opaque, A> {
    type Key = Self;
}
impl<K: 'static, const A: u32> private::Closed for Ptr<K, A> {}
fn pointer_type<const A: u32>() -> String {
    const { assert!(A < 1 << 24, "LLVM pointer space out of range") };
    if A == 0 {
        "ptr".into()
    } else {
        format!("ptr addrspace({A})")
    }
}
pub trait Referent: private::Closed + 'static {
    const VALID: ();
}
impl private::Closed for Opaque {}
impl Referent for Opaque {
    const VALID: () = ();
}
impl<K: Kind> Referent for K {
    const VALID: () = K::CHECK;
}
impl<K: Referent, const A: u32> Kind for Ptr<K, A> {
    const CHECK: () = {
        let () = K::VALID;
        assert!(A < 1 << 24, "LLVM pointer space out of range")
    };
    type Value<P> = Pointer<K, P, A>;
    fn ir() -> String {
        let () = Self::CHECK;
        pointer_type::<A>()
    }
    fn wrap<P>(_: Key, x: Source) -> Self::Value<P> {
        Pointer(x, PhantomData)
    }
    fn raw<P>(_: Key, x: Self::Value<P>) -> Source {
        x.0
    }
}
impl<K, P, const A: u32> Pointer<K, P, A> {
    pub fn id(self) -> PointerId<K, A> {
        PointerId(self.0, PhantomData)
    }
    pub fn opaque(self) -> Pointer<Opaque, P, A> {
        Pointer(self.0, PhantomData)
    }
    pub fn interpret<T: Type<Key: Fixed>>(self) -> Pointer<T::Key, P, A> {
        const { assert!(T::Key::BOUND <= i64::MAX as u128) };
        Pointer(self.0, PhantomData)
    }
    pub fn interpret_integer(self, width: u32) -> Result<IntAccess<P, A>, Error> {
        if !(1..=1 << 23).contains(&width) {
            return Err(Error::Width);
        }
        Ok(IntAccess(self.opaque(), width))
    }
}
pub struct IntAccess<P, const A: u32>(Pointer<Opaque, P, A>, u32);
pub struct RuntimeInt<P>(Source, u32, Inv<P>);
pub struct Struct<R>(Inv<R>);
pub struct Aggregate<K, P>(Source, Inv<(K, P)>);
impl<K, P> Copy for Aggregate<K, P> {}
impl<K, P> Clone for Aggregate<K, P> {
    fn clone(&self) -> Self {
        *self
    }
}
pub trait Record: 'static {
    type Fields: Fields;
}
pub trait Fields: private::Closed {
    fn ir() -> String;
    const BOUND: u128;
}
pub trait At<const N: usize>: Fields {
    type Element: Fixed;
}
impl<X: Type<Key: Fixed>, Y: Type<Key: Fixed>> private::Closed for (X, Y) {}
impl<X: Type<Key: Fixed>, Y: Type<Key: Fixed>> Fields for (X, Y) {
    fn ir() -> String {
        format!("{{ {}, {} }}", ty::<X>(), ty::<Y>())
    }
    const BOUND: u128 = X::Key::BOUND + Y::Key::BOUND + 32;
}
impl<X: Type<Key: Fixed>, Y: Type<Key: Fixed>> At<0> for (X, Y) {
    type Element = X::Key;
}
impl<X: Type<Key: Fixed>, Y: Type<Key: Fixed>> At<1> for (X, Y) {
    type Element = Y::Key;
}
impl<R: Record> private::Closed for Struct<R> {}
impl<R: Record> Kind for Struct<R> {
    type Value<P> = Aggregate<Self, P>;
    fn ir() -> String {
        const { assert!(Self::BOUND <= i64::MAX as u128) };
        R::Fields::ir()
    }
    fn wrap<P>(_: Key, x: Source) -> Self::Value<P> {
        Aggregate(x, PhantomData)
    }
    fn raw<P>(_: Key, x: Self::Value<P>) -> Source {
        x.0
    }
}
impl<T: Type<Key: Fixed>, const N: usize> Type for [T; N] {
    type Key = [T::Key; N];
}
impl<K: Fixed, const N: usize> private::Closed for [K; N] {}
impl<K: Fixed, const N: usize> Kind for [K; N] {
    const CHECK: () = K::CHECK;
    type Value<P> = Aggregate<Self, P>;
    fn ir() -> String {
        const { assert!(Self::BOUND <= i64::MAX as u128) };
        format!("[{N} x {}]", K::ir())
    }
    fn wrap<P>(_: Key, x: Source) -> Self::Value<P> {
        Aggregate(x, PhantomData)
    }
    fn raw<P>(_: Key, x: Self::Value<P>) -> Source {
        x.0
    }
}
/// Conservative static subdomain for this fixed target probe only.
pub trait Fixed: Kind {
    const BOUND: u128;
}
impl<R: Record> Fixed for Struct<R> {
    const BOUND: u128 = R::Fields::BOUND;
}
impl<K: Fixed, const N: usize> Fixed for [K; N] {
    const BOUND: u128 = K::BOUND * (N as u128);
}
impl<K: Referent, const A: u32> Fixed for Ptr<K, A> {
    const BOUND: u128 = {
        assert!(A < 1 << 24);
        8
    };
}
impl<const N: u32> Fixed for I<N> {
    const BOUND: u128 = Self::BITS as u128 + 16;
}

pub struct Field<R, const N: usize>(Inv<R>);
impl<R: Record, const N: usize> Field<R, N>
where
    R::Fields: At<N>,
{
    pub const fn new() -> Self {
        Self(PhantomData)
    }
    pub fn then<Inner: Path>(self, next: Inner) -> Then<Self, Inner>
    where
        Self: Path<Out = Inner::From>,
    {
        Then(self, next)
    }
}
pub struct Then<L, R>(L, R);
pub trait Path: private::Closed {
    type From: Fixed;
    type Out: Fixed;
    fn indices(&self) -> String;
}
impl<R, const N: usize> private::Closed for Field<R, N> {}
impl<R: Record, const N: usize> Path for Field<R, N>
where
    R::Fields: At<N>,
{
    type From = Struct<R>;
    type Out = <R::Fields as At<N>>::Element;
    fn indices(&self) -> String {
        format!(", i32 {N}")
    }
}
impl<L: Path, R: Path> private::Closed for Then<L, R> {}
impl<L: Path, R: Path<From = L::Out>> Path for Then<L, R> {
    type From = L::From;
    type Out = R::Out;
    fn indices(&self) -> String {
        self.0.indices() + &self.1.indices()
    }
}
impl<P> Emitter<'_, P> {
    pub fn alloca<T: Type<Key: Fixed>>(&mut self) -> Pointer<T::Key, P> {
        const {
            assert!(
                T::Key::BOUND <= i64::MAX as u128,
                "allocation outside fixed experiment"
            )
        };
        Pointer(self.body.emit(format!("alloca {}", ty::<T>())), PhantomData)
    }
    pub fn field_gep<F: Path, const A: u32>(
        &mut self,
        p: Pointer<F::From, P, A>,
        field: F,
    ) -> Pointer<F::Out, P, A> {
        Pointer(
            self.body.emit(format!(
                "getelementptr {}, {} {}, i32 0{}",
                F::From::ir(),
                pointer_type::<A>(),
                p.0.atom,
                field.indices()
            )),
            PhantomData,
        )
    }
    pub fn array_gep<K: Fixed, const N: usize, const A: u32, W: Exact>(
        &mut self,
        p: Pointer<[K; N], P, A>,
        i: IntValue<W, P>,
    ) -> Pointer<K, P, A> {
        Pointer(
            self.body.emit(format!(
                "getelementptr {}, {} {}, i32 0, i{} {}",
                <[K; N]>::ir(),
                pointer_type::<A>(),
                p.0.atom,
                i.bits(),
                i.0.atom
            )),
            PhantomData,
        )
    }
    pub fn load<K: Fixed, const A: u32>(&mut self, p: Pointer<K, P, A>) -> K::Value<P> {
        K::wrap(
            Key(()),
            self.body.emit(format!(
                "load {}, {} {}, align 1",
                K::ir(),
                pointer_type::<A>(),
                p.0.atom
            )),
        )
    }
    pub fn store<K: Fixed, const A: u32>(&mut self, v: K::Value<P>, p: Pointer<K, P, A>) {
        let v = K::raw(Key(()), v);
        self.body.lines.push(format!(
            "  store {} {}, {} {}, align 1",
            K::ir(),
            v.atom,
            pointer_type::<A>(),
            p.0.atom
        ))
    }
    pub fn admit_pointer<K, const A: u32>(
        &mut self,
        id: PointerId<K, A>,
    ) -> Result<Pointer<K, P, A>, Error> {
        self.body.admits(id.0)?;
        Ok(Pointer(id.0, PhantomData))
    }
    pub fn load_integer<const A: u32>(&mut self, p: IntAccess<P, A>) -> RuntimeInt<P> {
        RuntimeInt(
            self.body.emit(format!(
                "load i{}, {} {}, align 1",
                p.1,
                pointer_type::<A>(),
                p.0.0.atom
            )),
            p.1,
            PhantomData,
        )
    }
    pub fn extend_to_i64(&mut self, x: RuntimeInt<P>) -> Result<IntValue<I<64>, P>, Error> {
        if x.1 >= 64 {
            return Err(Error::Width);
        }
        Ok(wrap::<i64, P>(
            self.body.emit(format!("zext i{} {} to i64", x.1, x.0.atom)),
        ))
    }
    pub fn select_pointer<K, const A: u32>(
        &mut self,
        c: IntValue<I<1>, P>,
        a: Pointer<K, P, A>,
        b: Pointer<K, P, A>,
    ) -> Pointer<K, P, A> {
        if a.0 == b.0 {
            return a;
        }
        let ptr = pointer_type::<A>();
        Pointer(
            self.body.emit(format!(
                "select i1 {}, {ptr} {}, {ptr} {}",
                c.0.atom, a.0.atom, b.0.atom
            )),
            PhantomData,
        )
    }
}

/// Probe a portable schema with two independently evaluated target index limits.
/// This particular policy needs at least one addressable i64, not just a sized array.
pub struct Words(u64);
pub struct Layout64;
pub struct Layout32;
pub struct FirstSlot<L>(u64, Inv<L>);
impl Words {
    pub fn new(count: u64) -> Self {
        Self(count)
    }
    pub fn on64(&self) -> Result<FirstSlot<Layout64>, Error> {
        self.prove(i64::MAX as u64)
    }
    pub fn on32(&self) -> Result<FirstSlot<Layout32>, Error> {
        self.prove(i32::MAX as u64)
    }
    fn prove<L>(&self, limit: u64) -> Result<FirstSlot<L>, Error> {
        if self.0 == 0 || self.0 > limit / 8 {
            return Err(Error::Overflow);
        }
        Ok(FirstSlot(self.0, PhantomData))
    }
}
impl<P> Emitter<'_, P> {
    /// This transcript always targets the same 64-bit index policy with AS0 alloca.
    pub fn buffer(&mut self, plan: &FirstSlot<Layout64>) -> Pointer<I<64>, P> {
        Pointer(
            self.body.emit(format!("alloca i64, i64 {}", plan.0)),
            PhantomData,
        )
    }
}
