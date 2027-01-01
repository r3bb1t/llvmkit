//! Straight-line shape and initialization probe only. No replacement SSA engine.
use super::*;
pub struct Empty<K, P>(Source, Inv<(K, P)>);
pub struct Assigned<V>(V);
impl<V: Copy> Assigned<V> {
    pub fn read(&self) -> V {
        self.0
    }
    pub fn assign(&mut self, v: V) {
        self.0 = v;
    }
}
impl<K: Kind, P> Empty<K, P> {
    pub fn assign(self, v: K::Value<P>) -> Assigned<K::Value<P>> {
        Assigned(v)
    }
    pub fn poison(self) -> Assigned<K::Value<P>> {
        Assigned(K::wrap(Key(()), self.0))
    }
}
impl<P> Emitter<'_, P> {
    pub fn var<T: Type>(&self) -> Empty<T::Key, P> {
        let () = T::Key::CHECK;
        Empty(self.body.source(Atom::Poison), PhantomData)
    }
    pub fn initialized<W: Exact>(&self, x: IntValue<W, P>) -> Assigned<IntValue<W, P>> {
        Assigned(x)
    }
}
/// An append-only one-predecessor grammar for comparing call spelling.
pub struct Destination<K, P>(Inv<(K, P)>);
pub struct Edge<K: Kind, P>(K::Value<P>, Inv<(K, P)>);
pub struct Join<'a, S, K: Kind, P>(Block<'a, S, P>, K::Value<P>);
impl<K: Kind, P> Destination<K, P> {
    pub fn with_args(self, x: K::Value<P>) -> Edge<K, P> {
        Edge(x, PhantomData)
    }
}
impl<'a, S, P> Block<'a, S, P> {
    pub fn destination<T: Type>(&self) -> Destination<T::Key, P> {
        Destination(PhantomData)
    }
    pub fn br<K: Kind>(self, edge: Edge<K, P>) -> Join<'a, S, K, P> {
        let mut b = self;
        b.body.joined = true;
        let x = K::raw(Key(()), edge.0);
        let phi = format!("phi {} [ {}, %0 ]", K::ir(), x.atom);
        b.body.lines.push("  br label %join\njoin:".to_owned());
        let v = K::wrap(Key(()), b.body.emit(phi));
        Join(b, v)
    }
}
impl<S: Signature, K: Kind, P> Join<'_, S, K, P> {
    pub fn param(&self) -> K::Value<P> {
        self.1
    }
    pub fn ret(self, v: Local<S::Return, P>) {
        self.0.ret(v)
    }
}
