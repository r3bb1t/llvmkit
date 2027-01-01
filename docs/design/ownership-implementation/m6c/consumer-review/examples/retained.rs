//! A scheduling boundary keeps immutable evidence and leaves writer loans behind.
#![forbid(unsafe_code)]
use surface::*;
type Kernel = fn(i64, i64) -> i64;
struct Work {
    module: Module,
    function: Declaration<Kernel>,
    pair: EqualIds,
    plan: FirstSlot<Layout64>,
}
fn prepare(width: u32, count: u64) -> Result<Work, Error> {
    let plan = Words::new(count).on64()?;
    let mut module = Module::new()?;
    let (function, pair) = {
        bind_module!(m = &mut module);
        let f = m.declare::<Kernel>("first")?;
        let mut b = m.define(&f)?.entry();
        let (x, y) = b.params();
        let p = b.buffer(&plan);
        b.store(x, p);
        let old = b.load(p);
        let a = b.zext_to(old, width)?;
        let c = b.zext_to(y, width)?;
        let pair = b.match_width(a, c)?.with(|x, y| {
            let adjusted = b.int_add(x, x.signed64(-1));
            adjusted.retain_with(y)
        });
        (f, pair)
    };
    Ok(Work {
        module,
        function,
        pair,
        plan,
    })
}
impl Work {
    fn continue_module(mut self) -> Result<Module, Error> {
        self.module.scope(|mut m| {
            let mut other = m.add_function::<fn(i64) -> i64>("second")?.entry();
            let (seed,) = other.params();
            let buf = other.buffer(&self.plan);
            other.store(seed, buf);
            assert!(matches!(other.admit_pair(self.pair), Err(Error::Foreign)));
            let value = other.load(buf);
            other.ret(value);
            let mut b = m.resume(&self.function)?;
            let pair = b.admit_pair(self.pair)?;
            let result = pair.with(|x, y| {
                let mut reg = b.initialized(x);
                for _ in 0..3 {
                    reg.assign(b.int_add(reg.read(), y));
                }
                b.back_to_i64(reg.read())
            });
            b.ret(result);
            Ok::<_, Error>(())
        })?;
        // Width x2, equality, one failed origin check, both live endpoints.
        assert_eq!(self.module.counts().2, 6);
        Ok(self.module)
    }
}
fn main() -> Result<(), Error> {
    let schema = Words::new(1 << 28);
    assert!(schema.on64().is_ok());
    assert!(matches!(schema.on32(), Err(Error::Overflow)));
    assert!(matches!(Words::new(0).on64(), Err(Error::Overflow)));
    assert!(matches!(Words::new(u64::MAX).on64(), Err(Error::Overflow)));
    let work = prepare(137, 4)?;
    let owner = std::thread::spawn(move || work.continue_module())
        .join()
        .unwrap()?;
    print!("{}", owner.ir()?);
    Ok(())
}
