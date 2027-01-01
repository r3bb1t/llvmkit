//! One open tail with a dynamic number of closed blocks and explicit loop inputs.
//! See chain.md. The model uses a fixed name, labels and i64(i64,i64,i1).
#![forbid(unsafe_code)]
use std::marker::PhantomData;

mod ir {
    use super::*;
    #[derive(Clone, Copy)]
    enum Expr {
        X,
        Y,
        Bit,
        Int(i64),
        Phi(usize),
        Add(usize, usize),
    }
    #[derive(Clone, Copy)]
    pub struct Value<'id, T>(Expr, PhantomData<fn(&'id (), T) -> (&'id (), T)>);
    pub type Int<'id> = Value<'id, i64>;
    #[cfg(client)]
    impl Int<'_> {
        pub fn as_constant_int(self) -> Option<i64> {
            if let Expr::Int(n) = self.0 {
                Some(n)
            } else {
                None
            }
        }
    }
    type Adds = Vec<(Expr, Expr)>;
    enum Edge {
        Br,
        ToHeader { initial: Expr },
        Back { test: Expr, carried: Expr },
    }
    struct Closed {
        adds: Adds,
        edge: Edge,
    }
    #[derive(Default)]
    struct Graph {
        blocks: Vec<Closed>,
        tail: Adds,
        returned: Option<Expr>,
    }
    #[derive(Default)]
    pub struct Storage(Vec<Graph>);
    pub struct Module<'a, T = ()> {
        source: PhantomData<fn(T) -> T>,
        blocks: &'a [Closed],
        tail: &'a [(Expr, Expr)],
        returned: &'a Expr,
    }
    impl<'a, T> Module<'a, T> {
        fn view(self) -> Module<'a> {
            Module {
                source: PhantomData,
                blocks: self.blocks,
                tail: self.tail,
                returned: self.returned,
            }
        }
    }
    pub struct Plain;
    pub struct Header;
    pub struct Block<'a, 'id, S = Plain> {
        graph: &'a mut Graph,
        key: PhantomData<fn(&'id (), S) -> (&'id (), S)>,
    }
    impl Storage {
        pub fn entry<'id>(&mut self, _: generativity::Guard<'id>) -> Block<'_, 'id> {
            Block {
                graph: self.0.push_mut(Graph::default()),
                key: PhantomData,
            }
        }
        pub fn scoped<'a>(
            &'a mut self,
            f: impl for<'id> FnOnce(Block<'a, 'id>) -> Module<'a, &'id ()>,
        ) -> Module<'a> {
            generativity::make_guard!(id);
            f(self.entry(id)).view()
        }
        pub fn records(&self) -> impl Iterator<Item = (usize, usize, bool)> + '_ {
            self.0
                .iter()
                .map(|g| (g.blocks.len(), g.tail.len(), g.returned.is_some()))
        }
    }
    trait Step<'id> {
        type Before;
        type After;
        fn edge(self) -> Edge;
    }
    struct Jump;
    struct Enter<'id>(Int<'id>);
    struct Again<'id>(Value<'id, bool>, Int<'id>);
    impl<'id> Step<'id> for Jump {
        type Before = Plain;
        type After = Plain;
        fn edge(self) -> Edge {
            Edge::Br
        }
    }
    impl<'id> Step<'id> for Enter<'id> {
        type Before = Plain;
        type After = Header;
        fn edge(self) -> Edge {
            Edge::ToHeader { initial: self.0.0 }
        }
    }
    impl<'id> Step<'id> for Again<'id> {
        type Before = Header;
        type After = Plain;
        fn edge(self) -> Edge {
            Edge::Back {
                test: self.0.0,
                carried: self.1.0,
            }
        }
    }
    impl<'a, 'id, S> Block<'a, 'id, S> {
        pub fn params(&self) -> (Int<'id>, Int<'id>, Value<'id, bool>) {
            (
                Value(Expr::X, PhantomData),
                Value(Expr::Y, PhantomData),
                Value(Expr::Bit, PhantomData),
            )
        }
        pub fn constant(&self, x: i64) -> Int<'id> {
            Value(Expr::Int(x), PhantomData)
        }
        pub fn int_add(&mut self, x: Int<'id>, y: Int<'id>) -> Int<'id> {
            match (x.0, y.0) {
                (Expr::Int(a), Expr::Int(b)) => self.constant(a.wrapping_add(b)),
                (Expr::Int(0), _) => y,
                (_, Expr::Int(0)) => x,
                pair => {
                    let g = &mut self.graph;
                    let v = Expr::Add(g.blocks.len(), g.tail.len());
                    g.tail.push(pair);
                    Value(v, PhantomData)
                }
            }
        }
        pub fn with<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
            f(self)
        }
        fn advance<T: Step<'id, Before = S>>(self, step: T) -> Block<'a, 'id, T::After> {
            let edge = step.edge();
            let g = self.graph;
            let closed = g.blocks.push_mut(Closed {
                adds: Vec::new(),
                edge,
            });
            std::mem::swap(&mut closed.adds, &mut g.tail);
            Block {
                graph: g,
                key: PhantomData,
            }
        }
    }
    impl<'a, 'id> Block<'a, 'id> {
        pub fn br(self) -> Self {
            self.advance(Jump)
        }
        pub fn br_loop(self, initial: Int<'id>) -> (Block<'a, 'id, Header>, Int<'id>) {
            #[cfg(inside)]
            let _: Block<'a, 'id, Plain> = self.advance(Enter(initial));
            let header = self.advance(Enter(initial));
            let input = Value(Expr::Phi(header.graph.blocks.len()), PhantomData);
            (header, input)
        }
        pub fn ret(self, v: Int<'id>) -> Module<'a, &'id ()> {
            let Graph {
                blocks,
                tail,
                returned,
            } = self.graph;
            Module {
                blocks,
                tail,
                returned: returned.insert(v.0),
                source: PhantomData,
            }
        }
    }
    impl<'a, 'id> Block<'a, 'id, Header> {
        pub fn cond_br_loop(self, c: Value<'id, bool>, next: Int<'id>) -> Block<'a, 'id> {
            self.advance(Again(c, next))
        }
    }
    // Diagnostic printer outside publication. The paired edge shapes are
    // established only by the restricted transition functions above.
    fn show(e: Expr) -> String {
        match e {
            Expr::X => "%x".into(),
            Expr::Y => "%y".into(),
            Expr::Bit => "%c".into(),
            Expr::Int(n) => n.to_string(),
            Expr::Phi(b) => format!("%p{b}"),
            Expr::Add(b, i) => format!("%a{b}_{i}"),
        }
    }
    fn print_adds(b: usize, adds: &[(Expr, Expr)]) {
        for (i, &(x, y)) in adds.iter().enumerate() {
            println!("  %a{b}_{i} = add i64 {}, {}", show(x), show(y));
        }
    }
    impl<T> Module<'_, T> {
        pub fn print(&self, name: &str) {
            println!("; case {name}\ndefine i64 @chain(i64 %x, i64 %y, i1 %c) {{");
            let mut from = None;
            for (b, block) in self.blocks.iter().enumerate() {
                println!("b{b}:");
                match (from.take(), &block.edge) {
                    (Some((pred, seed)), Edge::Back { carried, .. }) => {
                        println!(
                            "  %p{b} = phi i64 [ {}, %b{pred} ], [ {}, %b{b} ]",
                            show(seed),
                            show(*carried)
                        );
                    }
                    (None, Edge::Br | Edge::ToHeader { .. }) => (),
                    _ => panic!("fixture: broken edge pairing"),
                }
                print_adds(b, &block.adds);
                let next = b + 1;
                match &block.edge {
                    Edge::Back { test, .. } => {
                        println!("  br i1 {}, label %b{b}, label %b{next}", show(*test))
                    }
                    Edge::ToHeader { initial } => {
                        from = Some((b, *initial));
                        println!("  br label %b{next}");
                    }
                    Edge::Br => println!("  br label %b{next}"),
                }
            }
            assert!(from.is_none());
            let b = self.blocks.len();
            println!("b{b}:");
            print_adds(b, self.tail);
            println!("  ret i64 {}\n}}", show(*self.returned));
        }
    }
}
use ir::*;
struct State<'id> {
    last: Int<'id>,
}
impl<'id> State<'id> {
    fn get(&self) -> Int<'id> {
        self.last
    }
    fn set(&mut self, v: Int<'id>) {
        self.last = v
    }
    fn step<S>(&mut self, b: &mut Block<'_, 'id, S>, y: Int<'id>) {
        self.set(b.int_add(self.get(), y))
    }
}
fn build<'a, 'id>(mut b: Block<'a, 'id>, n: usize) -> Module<'a, &'id ()> {
    let (x, y, c) = b.params();
    let mut state = State { last: x };
    for _ in 0..n {
        state.step(&mut b, y);
        b = b.br();
        let (mut header, z) = b.br_loop(state.get());
        #[cfg(too_early)]
        return header.ret(z);
        state.set(z);
        header.with(|w| state.step(w, y));
        b = header.cond_br_loop(c, state.get());
        #[cfg(again)]
        header.int_add(x, y);
        b.with(|w| state.step(w, w.constant(0)));
    }
    b.ret(state.get())
}
// Negative control. The unmarked callback result can come from any graph.
fn weak<'a>(
    s: &'a mut Storage,
    f: impl for<'id> FnOnce(Block<'a, 'id>) -> Module<'a>,
) -> Module<'a> {
    generativity::make_guard!(id);
    f(s.entry(id))
}
#[cfg(client)]
mod client;
fn main() {
    #[cfg(client)]
    client::exercise();
    // Fixture only. Overflow occurs before an allocation request to the host.
    assert!(std::panic::catch_unwind(|| Vec::<u32>::new().reserve(usize::MAX)).is_err());
    assert!(Vec::<u32>::new().try_reserve(usize::MAX).is_err());
    let mut interrupted = Storage::default();
    generativity::make_guard!(id);
    let mut e = interrupted.entry(id);
    let (x, y, _) = e.params();
    let sum = e.int_add(x, y);
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        e.with(|b| {
            b.int_add(sum, x);
            panic!("after a completed write")
        })
    }));
    assert!(outcome.is_err());
    e.ret(sum);
    assert!(interrupted.records().eq([(0, 2, true)]));
    let mut prior = Storage::default();
    let mut now = Storage::default();
    let old = prior.scoped(|e| build(e, 0));
    #[cfg(wrong_callback)]
    let _m = now.scoped(|e| {
        std::mem::forget(e);
        old
    });
    #[cfg(not(wrong_callback))]
    let _m = weak(&mut now, |e| {
        std::mem::forget(e);
        old
    });
    assert!(now.records().eq([(0, 0, false)]));
    assert!(prior.records().eq([(0, 0, true)]));
    let mut s = Storage::default();
    for n in [0, 1, 3, 64] {
        generativity::make_guard!(root);
        build(s.entry(root), n).print(&format!("direct{n}"));
        s.scoped(|e| build(e, n)).print(&format!("scoped{n}"));
    }
    assert!(s.records().all(|r| r.2));
    let mut archive = Storage::default();
    generativity::make_guard!(key);
    let b = archive.entry(key);
    let (x, y, _) = b.params();
    let (mut h, p) = b.br_loop(x);
    h.int_add(p, y);
    std::mem::forget(h);
    assert!(archive.records().eq([(1, 1, false)]));
    generativity::make_guard!(new);
    let b = archive.entry(new);
    let (x, _, _) = b.params();
    b.ret(x);
    assert!(archive.records().eq([(1, 1, false), (0, 0, true)]));
    #[cfg(foreign_tail)]
    {
        generativity::make_guard!(a);
        let x = s.entry(a).params().0;
        generativity::make_guard!(b);
        archive.entry(b).ret(x);
    }
    #[cfg(wrong_result)]
    {
        generativity::make_guard!(a);
        let b = s.entry(a);
        let c = b.params().2;
        b.ret(c);
    }
}
