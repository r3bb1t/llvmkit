#![forbid(unsafe_code)]
use roots::*;
type Sum = fn(i64, i64) -> i64;
fn twice<P>(mut out: Emitter<'_, P>, v: Int<P>) -> Int<P> {
    out.int_add(v, v)
}
fn build<R>(m: &mut Bound<'_, R>, name: &str) -> Result<(), Error> {
    let mut b = m.add_function::<Sum>(name)?.entry();
    let (x, y) = b.params();
    let v = b.int_add(x, y);
    let result = twice(b.emitter(), v);
    b.ret(result);
    Ok(())
}
fn library() -> Result<Module, Error> {
    let mut m = Module::new();
    m.scope(|mut module| build(&mut module, "nested"))?;
    Ok(m)
}
fn main() -> Result<(), Error> {
    let mut first = Module::new();
    let mut second = Module::new();
    let later = first.declare::<Sum>("before")?;
    first.scope(|mut module| {
        for name in ["sum", "another"] {
            build(&mut module, name)?;
        }
        let mut a = module.define(&later)?.entry();
        let (x, y) = a.params();
        let sum = a.int_add(x, y);
        let mut nested = library()?;
        println!("; case nested\n{}", nested.ir()?);
        second.scope(|mut other| {
            let mut b = other.add_function::<Sum>("before")?.entry();
            let (x, y) = b.params();
            let z = b.int_add(x, y);
            let end = twice(a.emitter(), sum);
            a.ret(end);
            b.ret(z);
            Ok::<_, Error>(())
        })?;
        build(&mut module, "last")
    })?;
    println!("; case first\n{}", first.ir()?);
    println!("; case second\n{}", second.ir()?);
    Ok(())
}
