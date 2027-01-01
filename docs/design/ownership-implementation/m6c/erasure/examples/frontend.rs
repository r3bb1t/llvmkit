//! A source-language frontend. Keys name source roles relative to the current environment.
//! See UPSTREAM.md for the distinction between Rust checks and LLVM verification.
#![forbid(unsafe_code)]
use refine::Integer;
use roots::{
    Admission, Bound, Error, Id, IntegerOps, Module, OwnedFunction, Value, WidthPair, bind_module,
};

type Sig = fn(i64, i64) -> i64;

// This type is always indexed by an exact shape. The old lab calls it Value.
fn recurrence<P, T: Integer, E: IntegerOps<P>>(
    e: &mut E,
    mut x: Value<P, T>,
    y: Value<P, T>,
    n: usize,
) -> Value<P, T> {
    for _ in 0..n {
        let sum = e.int_add(x, y);
        x = e.int_mul(sum, y);
    }
    x
}

struct Locals {
    total: Id<i64>,
    factors: WidthPair,
}
struct Total;
struct Factors;
trait Key {
    type Item;
    fn get(self, locals: &Locals) -> &Self::Item;
    fn set(self, locals: &mut Locals, item: Self::Item);
}
impl Key for Total {
    type Item = Id<i64>;
    fn get(self, locals: &Locals) -> &Self::Item {
        &locals.total
    }
    fn set(self, locals: &mut Locals, item: Self::Item) {
        locals.total = item;
    }
}
impl Key for Factors {
    type Item = WidthPair;
    fn get(self, locals: &Locals) -> &Self::Item {
        &locals.factors
    }
    fn set(self, locals: &mut Locals, item: Self::Item) {
        locals.factors = item;
    }
}
impl Locals {
    fn get<K: Key>(&self, key: K) -> &K::Item {
        key.get(self)
    }
    fn set<K: Key>(&mut self, key: K, item: K::Item) {
        key.set(self, item);
    }
}

struct Frontend {
    function: OwnedFunction<Sig>,
    locals: Locals,
}
impl Frontend {
    fn new(bits: u32) -> Result<Self, Error> {
        let mut function = OwnedFunction::<Sig>::new("polynomial")?;
        let locals = function.visit(|b| {
            let (x, y) = b.params();
            let total = b.id(x);
            let a = b.zext_to(x, bits).unwrap();
            let c = b.zext_to(y, bits).unwrap();
            let wrong = b.zext_to(y, bits + 1).unwrap();
            assert!(b.retain_pair(a, wrong).is_err());
            let factors = b.retain_pair(a, c).unwrap();
            Locals { total, factors }
        });
        Ok(Self { function, locals })
    }
    fn step(&mut self, n: usize) -> Result<(), Admission> {
        let locals = &mut self.locals;
        self.function.visit(|b| {
            let old = b.admit(locals.get(Total))?;
            let (mut wide, x, y) = b.admit_pair(locals.get(Factors))?;
            let product = recurrence(&mut wide, x, y, n);
            let low = wide.low_word(product);
            let next = recurrence(b, old, low, n);
            locals.set(Total, b.id(next));
            Ok(())
        })
    }
    fn emit(self) -> Module {
        self.function.with_entry(|b| {
            let total = b.admit(self.locals.get(Total)).unwrap();
            b.ret(total)
        })
    }
}
fn build<R>(module: &mut Bound<'_, R>, name: &str) -> Result<(), Error> {
    let mut b = module.add_function::<Sig>(name)?.entry();
    let (x, y) = b.params();
    let z = recurrence(&mut b, x, y, 2);
    b.ret(z);
    Ok(())
}
fn main() -> Result<(), Error> {
    let app = Frontend::new(137)?;
    let mut other = Frontend::new(99)?;
    other.function.visit(|b| {
        assert!(matches!(
            b.admit(app.locals.get(Total)),
            Err(Admission::ForeignOwner)
        ));
        assert!(matches!(
            b.admit_pair(app.locals.get(Factors)),
            Err(Admission::ForeignOwner)
        ));
    });
    let mut jobs = [app, other];
    for count in [1, 0, 3] {
        jobs.reverse();
        for job in &mut jobs {
            job.step(count).unwrap();
        }
    }
    for (index, job) in jobs.into_iter().enumerate() {
        println!("; case source-{index}\n{}", job.emit().ir()?);
    }
    let mut first = Module::new();
    let mut second = Module::new();
    bind_module!(lexical = &mut first);
    build(&mut lexical, "ordinary")?;
    second.scope(|mut root| build(&mut root, "scoped"))?;
    println!("; case lexical\n{}", first.ir()?);
    println!("; case scoped\n{}", second.ir()?);
    Ok(())
}
