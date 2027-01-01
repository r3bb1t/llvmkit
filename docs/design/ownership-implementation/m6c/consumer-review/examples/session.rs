#![forbid(unsafe_code)]
use surface::*;
type Sig = fn(i64, i64) -> i64;
enum Stage {
    Start,
    Added(IntId<I<64>>),
    Closed,
}
struct Session {
    owner: Module,
    cursor: Declaration<Sig>,
    stage: Stage,
}
fn add<P>(
    out: &mut Emitter<'_, P>,
    a: IntValue<I<64>, P>,
    b: IntValue<I<64>, P>,
) -> IntValue<I<64>, P> {
    let mut reg = out.local::<i64>().assign(a);
    let sum = out.int_add(reg.read(), b);
    reg.assign(sum);
    reg.read()
}
impl Session {
    fn start() -> Result<Self, Error> {
        let mut owner = Module::new()?;
        let cursor = owner.scope(|mut m| m.declare::<Sig>("step"))?;
        Ok(Self {
            owner,
            cursor,
            stage: Stage::Start,
        })
    }
    fn step(&mut self, after: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
        bind_module!(m = &mut self.owner);
        match self.stage {
            Stage::Start => {
                let mut entry = m.define(&self.cursor)?.entry();
                let (a, b) = entry.params();
                let value = add(&mut entry, a, b);
                self.stage = Stage::Added(value.id());
                after()
            }
            Stage::Added(id) => {
                let mut entry = m.resume(&self.cursor)?;
                let previous = entry.admit(id)?;
                let product = entry.int_mul(previous, 2u64);
                entry.ret(product);
                self.stage = Stage::Closed;
                after()
            }
            Stage::Closed => Err(Error::Closed),
        }
    }
}
fn main() -> Result<(), Error> {
    let mut s = Session::start()?;
    assert_eq!(s.step(|| Err(Error::Interrupted)), Err(Error::Interrupted));
    assert_eq!(s.owner.counts(), (1, 1, 0));
    let mut done = std::thread::spawn(move || {
        s.step(|| Ok(()))?;
        Ok::<_, Error>(s)
    })
    .join()
    .unwrap()?;
    assert_eq!(done.owner.counts(), (1, 3, 1));
    assert_eq!(done.step(|| Ok(())), Err(Error::Closed));
    done.owner.scope(|mut m| {
        let b = m.add_function::<fn(Ptr<i64>) -> Ptr<i64>>("edge")?.entry();
        let (p,) = b.params();
        let head = b.destination::<Ptr<i64>>();
        let mut saved = b.local::<Ptr<i64>>().poison();
        saved.assign(p);
        let join = b.br(head.with_args(saved.read()));
        let v = join.param();
        join.ret(v);
        Ok::<_, Error>(())
    })?;
    print!("{}", done.owner.ir()?);
    Ok(())
}
