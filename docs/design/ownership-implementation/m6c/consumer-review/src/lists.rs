//! Probe arity-independent static and role-specific runtime argument transport.
use super::*;
pub struct Routine<L, R>(Inv<(L, R)>);
pub struct Run<T, const N: usize, Rest = ()>(Inv<(T, Rest)>);
pub trait List: private::Closed + 'static {
    type Values<P>;
    type Normal: 'static;
    const LEN: usize;
    #[doc(hidden)]
    fn project<P>(_: Key, base: Source, n: usize) -> Self::Values<P>;
    #[doc(hidden)]
    fn names(_: Key, out: &mut Vec<String>);
    #[doc(hidden)]
    fn format<P>(_: Key, values: Self::Values<P>, out: &mut Vec<String>);
}
impl private::Closed for () {}
impl List for () {
    type Values<P> = ();
    type Normal = ();
    const LEN: usize = 0;
    fn project<P>(_: Key, _: Source, _: usize) {}
    fn names(_: Key, _: &mut Vec<String>) {}
    fn format<P>(_: Key, _: (), _: &mut Vec<String>) {}
}
impl<T: Type, const N: usize, L: List> private::Closed for Run<T, N, L> {}
impl<T: Type, const N: usize, L: List> List for Run<T, N, L> {
    type Values<P> = ([Local<T, P>; N], L::Values<P>);
    type Normal = Run<T::Key, N, L::Normal>;
    const LEN: usize = N + L::LEN;
    fn project<P>(_: Key, base: Source, n: usize) -> Self::Values<P> {
        (
            std::array::from_fn(|i| {
                wrap::<T, P>(Source {
                    atom: Atom::Param(n + i),
                    ..base
                })
            }),
            L::project::<P>(Key(()), base, n + N),
        )
    }
    fn names(_: Key, out: &mut Vec<String>) {
        for _ in 0..N {
            out.push(format!("{} %p{}", ty::<T>(), out.len()));
        }
        L::names(Key(()), out)
    }
    fn format<P>(_: Key, values: Self::Values<P>, out: &mut Vec<String>) {
        for v in values.0 {
            out.push(format!("{} {}", ty::<T>(), raw::<T, P>(v).atom));
        }
        L::format::<P>(Key(()), values.1, out)
    }
}
impl<L: List, R: Type> private::Closed for Routine<L, R> {}
impl<L: List, R: Type> Signature for Routine<L, R> {
    type Canonical = Routine<L::Normal, R::Key>;
    type Return = R;
    type Params<P> = L::Values<P>;
    fn header(_: Key, name: &str) -> String {
        const { assert!(L::LEN < (1 << 27) - 1, "call operand budget") };
        let mut out = Vec::new();
        L::names(Key(()), &mut out);
        format!("{} @{name}({})", ty::<R>(), out.join(", "))
    }
    fn params<P>(_: Key, base: Source) -> Self::Params<P> {
        L::project::<P>(Key(()), base, 0)
    }
    fn args<P>(_: Key, x: L::Values<P>) -> String {
        let mut out = Vec::new();
        L::format::<P>(Key(()), x, &mut out);
        out.join(", ")
    }
}
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Param {
    Integer(u32),
    Pointer(u32),
}
fn spelling((role, x): (Param, Source)) -> String {
    match role {
        Param::Integer(n) => format!("i{n} {}", x.atom),
        Param::Pointer(0) => format!("ptr {}", x.atom),
        Param::Pointer(n) => format!("ptr addrspace({n}) {}", x.atom),
    }
}
pub trait CallInput<P>: private::Closed {
    #[doc(hidden)]
    fn lower(self, _: Key) -> (Param, Source);
}
impl<P, W: Exact> CallInput<P> for IntValue<W, P> {
    fn lower(self, _: Key) -> (Param, Source) {
        (Param::Integer(self.bits()), self.0)
    }
}
impl<P, K, const A: u32> private::Closed for Pointer<K, P, A> {}
impl<P, K, const A: u32> CallInput<P> for Pointer<K, P, A> {
    fn lower(self, _: Key) -> (Param, Source) {
        (Param::Pointer(A), self.0)
    }
}
pub struct Arguments<P>(Vec<(Param, Source)>, Inv<P>);
impl<P> Arguments<P> {
    pub fn push(&mut self, v: impl CallInput<P>) {
        self.0.push(v.lower(Key(())))
    }
}
pub struct Variadic<P, L, B = ()>(Pointer<Opaque, P>, IntValue<I<32>, P>, L, B);
pub struct More<L, A>(L, A);
pub struct Review<A, B>(A, B);
pub trait Tail<P>: private::Closed {
    const LEN: usize;
    #[doc(hidden)]
    fn write(self, _: Key, to: &mut String);
}
impl<P> Tail<P> for () {
    const LEN: usize = 0;
    fn write(self, _: Key, _: &mut String) {}
}
impl<L, A> private::Closed for More<L, A> {}
impl<P, L: Tail<P>, A: CallInput<P>> Tail<P> for More<L, A> {
    const LEN: usize = L::LEN + 1;
    fn write(self, _: Key, to: &mut String) {
        self.0.write(Key(()), to);
        *to += ", ";
        *to += &spelling(self.1.lower(Key(())));
    }
}
impl<P, L: Tail<P>> Variadic<P, L> {
    pub fn arg<A: CallInput<P>>(self, x: A) -> Variadic<P, More<L, A>> {
        Variadic(self.0, self.1, More(self.2, x), ())
    }
    pub fn review_bundle<A: CallInput<P>, B: CallInput<P>>(
        self,
        x: (A, B),
    ) -> Variadic<P, L, Review<A, B>> {
        Variadic(self.0, self.1, self.2, Review(x.0, x.1))
    }
}
impl<P> Emitter<'_, P> {
    pub fn arguments(&self) -> Arguments<P> {
        Arguments(Vec::new(), PhantomData)
    }
    /// Runtime fixed prefix, i32 return and an explicit caller-supplied ABI.
    pub fn call_runtime(
        &mut self,
        target: Pointer<Opaque, P>,
        signature: &[Param],
        args: &Arguments<P>,
    ) -> Result<IntValue<I<32>, P>, Error> {
        if signature.len() >= (1 << 27) - 1 {
            return Err(Error::Overflow);
        }
        if !args.0.iter().map(|(k, _)| k).eq(signature.iter()) {
            return Err(Error::Signature);
        }
        let text = args
            .0
            .iter()
            .copied()
            .map(spelling)
            .collect::<Vec<_>>()
            .join(", ");
        Ok(wrap::<i32, P>(
            self.body
                .emit(format!("call i32 {}({text})", target.0.atom)),
        ))
    }
    pub fn variadic(&self, p: Pointer<Opaque, P>, x: IntValue<I<32>, P>) -> Variadic<P, ()> {
        Variadic(p, x, (), ())
    }
    pub fn plain<L: Tail<P>>(&mut self, args: Variadic<P, L>) -> IntValue<I<32>, P> {
        const { assert!(L::LEN + 2 < 1 << 27) };
        let mut text = format!(
            "call i32 (i32, ...) {}(i32 {}",
            args.0.0.atom, args.1.0.atom
        );
        args.2.write(Key(()), &mut text);
        text.push(')');
        wrap::<i32, P>(self.body.emit(text))
    }
    pub fn emit_call<L: Tail<P>, A: CallInput<P>, B: CallInput<P>>(
        &mut self,
        args: Variadic<P, L, Review<A, B>>,
    ) -> IntValue<I<32>, P> {
        const { assert!(L::LEN + 4 < 1 << 27) };
        let mut text = format!(
            "call i32 (i32, ...) {}(i32 {}",
            args.0.0.atom, args.1.0.atom
        );
        args.2.write(Key(()), &mut text);
        text += &format!(
            ") [ \"review\"({}, {}) ]",
            spelling(args.3.0.lower(Key(()))),
            spelling(args.3.1.lower(Key(())))
        );
        wrap::<i32, P>(self.body.emit(text))
    }
}
