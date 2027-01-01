use super::*;
pub struct Vector<E, const N: u32>(Inv<E>);
pub struct Scalable<E, const N: u32>(Inv<E>);
pub struct Half;
pub struct BFloat;
pub struct Fp128;
pub struct X86Fp80;
pub struct PpcFp128;
pub trait Float: Fixed {}
pub trait Lane: Kind {}
impl<const N: u32> Lane for I<N> {}
impl<K: Referent, const A: u32> Lane for Ptr<K, A> {}
pub struct FloatValue<K, P>(Source, Inv<(K, P)>);
impl<K, P> Copy for FloatValue<K, P> {}
impl<K, P> Clone for FloatValue<K, P> {
    fn clone(&self) -> Self {
        *self
    }
}
macro_rules! float {
    ($($t:ty=$name:literal),*)=>{$(
        impl Type for $t{type Key=Self;}
        impl private::Closed for $t{}
        impl Float for $t{}
        impl Lane for $t{}
        impl Fixed for $t{const BOUND:u128=16;}
        impl Kind for $t{
            type Value<P>=FloatValue<Self,P>;
            fn ir()->String{$name.to_owned()}
            fn wrap<P>(_:Key,x:Source)->Self::Value<P>{FloatValue(x,PhantomData)}
            fn raw<P>(_:Key,x:Self::Value<P>)->Source{x.0}
        }
    )*}
}
float!(
    f32 = "float",
    f64 = "double",
    Half = "half",
    BFloat = "bfloat",
    Fp128 = "fp128",
    X86Fp80 = "x86_fp80",
    PpcFp128 = "ppc_fp128"
);
pub struct VectorValue<V, P>(Source, Inv<(V, P)>);
impl<V, P> Copy for VectorValue<V, P> {}
impl<V, P> Clone for VectorValue<V, P> {
    fn clone(&self) -> Self {
        *self
    }
}
pub trait Lanes: Kind {
    type Element: Lane;
    type Mask: Kind;
}
macro_rules! vector {
    ($form:ident,$prefix:literal) => {
        impl<T: Type<Key: Lane>, const N: u32> Type for $form<T, N> {
            type Key = $form<T::Key, N>;
        }
        impl<T: Lane, const N: u32> private::Closed for $form<T, N> {}
        impl<K: Lane, const N: u32> Lanes for $form<K, N> {
            type Element = K;
            type Mask = $form<I<1>, N>;
        }
        impl<K: Lane, const N: u32> Kind for $form<K, N> {
            const CHECK: () = {
                let () = K::CHECK;
                assert!(N > 0, "empty vector")
            };
            type Value<P> = VectorValue<Self, P>;
            fn ir() -> String {
                const { assert!(N > 0, "empty vector") };
                format!("<{}{N} x {}>", $prefix, K::ir())
            }
            fn wrap<P>(_: Key, x: Source) -> Self::Value<P> {
                VectorValue(x, PhantomData)
            }
            fn raw<P>(_: Key, x: Self::Value<P>) -> Source {
                x.0
            }
        }
    };
}
vector!(Vector, "");
vector!(Scalable, "vscale x ");
impl<K: Lane + Fixed, const N: u32> Fixed for Vector<K, N> {
    const BOUND: u128 = K::BOUND * (N as u128) * 2;
}
pub struct PartialVector<K, P>(Source, u32, Inv<(K, P)>);
impl<K: Lane, P, const N: u32> VectorValue<Vector<K, N>, P> {
    pub fn runtime_length(self) -> PartialVector<K, P> {
        PartialVector(self.0, N, PhantomData)
    }
}
impl<K: Lane, P> PartialVector<K, P> {
    pub fn lanes(&self) -> u32 {
        self.1
    }
}
impl<P> Emitter<'_, P> {
    pub fn extract<K: Lane>(
        &mut self,
        x: &PartialVector<K, P>,
        index: IntValue<I<32>, P>,
    ) -> K::Value<P> {
        K::wrap(
            Key(()),
            self.body.emit(format!(
                "extractelement <{} x {}> {}, i32 {}",
                x.1,
                K::ir(),
                x.0.atom,
                index.0.atom
            )),
        )
    }
    pub fn vector_add<V: Lanes<Element: Static>>(
        &mut self,
        a: VectorValue<V, P>,
        b: VectorValue<V, P>,
    ) -> VectorValue<V, P> {
        VectorValue(
            self.body
                .emit(format!("add {} {}, {}", V::ir(), a.0.atom, b.0.atom)),
            PhantomData,
        )
    }
    pub fn vector_eq<V: Lanes<Element: Static>>(
        &mut self,
        a: VectorValue<V, P>,
        b: VectorValue<V, P>,
    ) -> VectorValue<V::Mask, P> {
        VectorValue(
            self.body
                .emit(format!("icmp eq {} {}, {}", V::ir(), a.0.atom, b.0.atom)),
            PhantomData,
        )
    }
    pub fn fadd<F: Float>(&mut self, a: FloatValue<F, P>, b: FloatValue<F, P>) -> FloatValue<F, P> {
        FloatValue(
            self.body
                .emit(format!("fadd {} {}, {}", F::ir(), a.0.atom, b.0.atom)),
            PhantomData,
        )
    }
}
