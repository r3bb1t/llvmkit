use super::*;

/// A signless LLVM integer, including nonstandard widths.
#[derive(Clone, Copy)]
pub struct I<const N: u32>;
pub trait Static: Exact + Kind {
    const BITS: u32;
}
impl<const N: u32> private::Closed for I<N> {}
impl<const N: u32> Static for I<N> {
    const BITS: u32 = {
        assert!(N > 0 && N <= 1 << 23, "LLVM integer width out of range");
        N
    };
}
impl<const N: u32> Type for I<N> {
    type Key = Self;
}
pub trait Exact: private::Closed + Copy {
    fn bits(self) -> u32;
}
impl<const N: u32> Exact for I<N> {
    fn bits(self) -> u32 {
        Self::BITS
    }
}
impl<const N: u32> Kind for I<N> {
    const CHECK: () = {
        let _ = Self::BITS;
    };
    type Value<P> = IntValue<Self, P>;
    fn ir() -> String {
        format!("i{}", Self::BITS)
    }
    fn wrap<P>(_: Key, x: Source) -> Self::Value<P> {
        IntValue(x, I, PhantomData)
    }
    fn raw<P>(_: Key, x: Self::Value<P>) -> Source {
        x.0
    }
}
/// A single runtime width, fresh per equality introduction.
#[derive(Clone, Copy)]
pub struct Same<'id>(u32, Inv<&'id ()>);
impl private::Closed for Same<'_> {}
impl Exact for Same<'_> {
    fn bits(self) -> u32 {
        self.0
    }
}
pub struct Wide<P>(Source, u32, Inv<P>);
impl<P> Copy for Wide<P> {}
impl<P> Clone for Wide<P> {
    fn clone(&self) -> Self {
        *self
    }
}
pub struct Pair<P>(Wide<P>, Wide<P>);
impl<P> Pair<P> {
    pub fn with<T>(
        &self,
        run: impl for<'id> FnOnce(IntValue<Same<'id>, P>, IntValue<Same<'id>, P>) -> T,
    ) -> T {
        let w = Same(self.0.1, PhantomData);
        run(
            IntValue(self.0.0, w, PhantomData),
            IntValue(self.1.0, w, PhantomData),
        )
    }
}
pub struct IntValue<W, P>(pub(super) Source, W, Inv<P>);
impl<W: Copy, P> Copy for IntValue<W, P> {}
impl<W: Copy, P> Clone for IntValue<W, P> {
    fn clone(&self) -> Self {
        *self
    }
}
pub struct IntId<W>(Source, W);
impl<W: Copy> Copy for IntId<W> {}
impl<W: Copy> Clone for IntId<W> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<W: Static, P> IntValue<W, P> {
    pub fn id(self) -> IntId<W> {
        IntId(self.0, self.1)
    }
}
impl<W: Exact, P> IntValue<W, P> {
    pub fn bits(self) -> u32 {
        self.1.bits()
    }
    pub fn unsigned_like(self, bits: u128) -> Result<Self, Error> {
        if self.bits() < 128 && bits >> self.bits() != 0 {
            return Err(Error::Overflow);
        }
        Ok(Self(
            Source {
                atom: Atom::Constant(bits),
                ..self.0
            },
            self.1,
            PhantomData,
        ))
    }
}
pub trait Operand<P>: private::Closed {
    type W: Exact;
    #[doc(hidden)]
    fn get(self, _: Key, anchor: Source) -> IntValue<Self::W, P>;
}
impl<W: Exact, P> private::Closed for IntValue<W, P> {}
impl<W: Exact, P> Operand<P> for IntValue<W, P> {
    type W = W;
    fn get(self, _: Key, _: Source) -> Self {
        self
    }
}
macro_rules! native {
    ($($t:ty=$n:literal),*)=>{$(
       impl Type for $t { type Key=I<$n>; }
       impl private::Closed for $t{}
       impl<P> Operand<P> for $t{
          type W=I<$n>;
          fn get(self,_:Key,base:Source)->IntValue<Self::W,P>{
             let bits=(self as u128)&(u128::MAX>>(128-$n));
             IntValue(Source{atom:Atom::Constant(bits),..base},I,PhantomData)
          }
       }
    )*}
}
native!(
    bool = 1,
    i8 = 8,
    u8 = 8,
    i16 = 16,
    u16 = 16,
    i32 = 32,
    u32 = 32,
    i64 = 64,
    u64 = 64,
    i128 = 128,
    u128 = 128
);
impl<const N: u32> I<N> {
    pub fn unsigned<const V: u128>() -> Bits<N> {
        const {
            assert!(
                Self::BITS >= 128 || V >> N == 0,
                "unsigned literal out of range"
            )
        };
        Bits(V)
    }
    pub fn signed<const V: i128>() -> Bits<N> {
        const {
            assert!(Self::BITS <= 128, "experiment uses a u128 payload");
            let shift = 128 - N;
            assert!((V << shift) >> shift == V, "signed literal out of range");
            Bits((V as u128) & (u128::MAX >> shift))
        }
    }
}
pub struct Bits<const N: u32>(u128);
impl<const N: u32> private::Closed for Bits<N> {}
impl<P, const N: u32> Operand<P> for Bits<N> {
    type W = I<N>;
    fn get(self, _: Key, base: Source) -> IntValue<Self::W, P> {
        IntValue(
            Source {
                atom: Atom::Constant(self.0),
                ..base
            },
            I,
            PhantomData,
        )
    }
}
impl<P> Emitter<'_, P> {
    fn binary<L: Operand<P>>(
        &mut self,
        op: Bin,
        l: L,
        r: impl Operand<P, W = L::W>,
    ) -> IntValue<L::W, P> {
        let base = self.body.source(Atom::Constant(0));
        let a = l.get(Key(()), base);
        let b = r.get(Key(()), base);
        let bits = a.bits();
        if let (Atom::Constant(x), Atom::Constant(y)) = (a.0.atom, b.0.atom)
            && bits <= 128
        {
            let z = match op {
                Bin::Add => x.wrapping_add(y),
                Bin::Mul => x.wrapping_mul(y),
            };
            return IntValue(
                self.body
                    .source(Atom::Constant(z & (u128::MAX >> (128 - bits)))),
                a.1,
                PhantomData,
            );
        }
        let name = match op {
            Bin::Add => "add",
            Bin::Mul => "mul",
        };
        IntValue(
            self.body
                .emit(format!("{name} i{bits} {}, {}", a.0.atom, b.0.atom)),
            a.1,
            PhantomData,
        )
    }
    pub fn int_add<L: Operand<P>>(
        &mut self,
        l: L,
        r: impl Operand<P, W = L::W>,
    ) -> IntValue<L::W, P> {
        self.binary(Bin::Add, l, r)
    }
    pub fn int_mul<L: Operand<P>>(
        &mut self,
        l: L,
        r: impl Operand<P, W = L::W>,
    ) -> IntValue<L::W, P> {
        self.binary(Bin::Mul, l, r)
    }
    pub fn admit<W: Static>(&mut self, id: IntId<W>) -> Result<IntValue<W, P>, Error> {
        self.body.admits(id.0)?;
        Ok(IntValue(id.0, id.1, PhantomData))
    }
    pub fn zext<D: Type<Key: Static>>(&mut self, x: IntValue<impl Static, P>) -> Local<D, P> {
        x.extend::<D>(self.body)
    }
    pub fn trunc<D: Type<Key: Static>>(&mut self, x: IntValue<impl Static, P>) -> Local<D, P> {
        x.reduce::<D>(self.body)
    }
    pub fn zext_to(&mut self, x: IntValue<I<64>, P>, width: u32) -> Result<Wide<P>, Error> {
        let plan = Extension::from_i64(width)?;
        self.body.admissions += 1;
        Ok(Wide(self.emit_zext(x, plan.0), width, PhantomData))
    }
    pub fn match_width(&mut self, left: Wide<P>, right: Wide<P>) -> Result<Pair<P>, Error> {
        self.body.admissions += 1;
        if left.1 == right.1 {
            Ok(Pair(left, right))
        } else {
            Err(Error::Unequal)
        }
    }
    pub fn back_to_i64(&mut self, x: IntValue<Same<'_>, P>) -> IntValue<I<64>, P> {
        wrap::<i64, P>(
            self.body
                .emit(format!("trunc i{} {} to i64", x.bits(), x.0.atom)),
        )
    }
}
enum Bin {
    Add,
    Mul,
}
impl<W: Static, P> IntValue<W, P> {
    fn extend<D: Type<Key: Static>>(self, b: &mut Body) -> Local<D, P> {
        const { assert!(W::BITS < D::Key::BITS, "zext must increase width") };
        wrap::<D, P>(b.emit(format!(
            "zext i{} {} to {}",
            W::BITS,
            self.0.atom,
            ty::<D>()
        )))
    }
    fn reduce<D: Type<Key: Static>>(self, b: &mut Body) -> Local<D, P> {
        const { assert!(W::BITS > D::Key::BITS, "trunc must decrease width") };
        wrap::<D, P>(b.emit(format!(
            "trunc i{} {} to {}",
            W::BITS,
            self.0.atom,
            ty::<D>()
        )))
    }
}

/// Persist the exact *relation*. No choice of endpoints or width by the reader.
#[derive(Clone, Copy)]
pub struct EqualIds(Source, Source, u32);
impl<'w, P> IntValue<Same<'w>, P> {
    pub fn retain_with(self, y: Self) -> EqualIds {
        EqualIds(self.0, y.0, self.bits())
    }
    /// In this probe Same can only be introduced by two extensions from i64.
    pub fn signed64(self, n: i64) -> Self {
        Self(
            Source {
                atom: Atom::Signed(n),
                ..self.0
            },
            self.1,
            PhantomData,
        )
    }
}
impl<P> Emitter<'_, P> {
    pub fn admit_pair(&mut self, ids: EqualIds) -> Result<Pair<P>, Error> {
        self.body.admits(ids.0)?;
        self.body.admits(ids.1)?;
        Ok(Pair(
            Wide(ids.0, ids.2, PhantomData),
            Wide(ids.1, ids.2, PhantomData),
        ))
    }
}

/// One runtime choice. Reopen freely without validating the number again.
pub struct Extension(u32);
impl Extension {
    pub fn from_i64(n: u32) -> Result<Self, Error> {
        if !(65..=1 << 23).contains(&n) {
            return Err(Error::Width);
        }
        Ok(Self(n))
    }
    pub fn with<T>(&self, run: impl for<'w> FnOnce(Same<'w>) -> T) -> T {
        run(Same(self.0, PhantomData))
    }
}
impl<P> Emitter<'_, P> {
    fn emit_zext(&mut self, x: IntValue<I<64>, P>, width: u32) -> Source {
        self.body.emit(format!("zext i64 {} to i{width}", x.0.atom))
    }
    pub fn extend<'w>(&mut self, x: IntValue<I<64>, P>, w: Same<'w>) -> IntValue<Same<'w>, P> {
        IntValue(self.emit_zext(x, w.0), w, PhantomData)
    }
}
