//! Two unrelated libraries and an intentionally abandoned root.
#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;
fn repeat(m: &mut Bound<'_, impl Sized>, name: &str) -> Result<(), Error> {
    let mut entry = m.add_function::<Pair>(name)?.entry();
    let (x, y) = entry.params();
    let v = entry.int_add(x, y);
    entry.ret(v);
    Ok(())
}
fn dependency() -> Result<Module, Error> {
    let mut owned = Module::new();
    bind_module!(m = &mut owned);
    repeat(&mut m, "inner")?;
    Ok(owned)
}
fn main() -> Result<(), Error> {
    let mut left = Module::new();
    let mut right = Module::new();
    bind_module!(a = &mut left);
    bind_module!(b = &mut right);
    for name in ["sum", "again"] {
        repeat(&mut a, name)?;
        repeat(&mut b, name)?;
    }
    let mut first = a.add_function::<Pair>("last")?.entry();
    let (x, y) = first.params();
    let z = first.int_mul(x, y);
    let mut from_dependency = dependency()?;
    let mut second = b.add_function::<Pair>("last")?.entry();
    let (x, y) = second.params();
    let result = second.int_add(x, y);
    second.ret(result);
    first.ret(z);
    println!("; case lexical-left\n{}", left.ir()?);
    println!("; case lexical-right\n{}", right.ir()?);
    println!("; case dependency\n{}", from_dependency.ir()?);
    // Re-enter the same expansion site. No hidden slot is consumed.
    let mut abandoned = Module::new();
    for name in ["one", "two"] {
        bind_module!(local = &mut abandoned);
        repeat(&mut local, name)?;
        let _lost = std::mem::ManuallyDrop::new(local);
    }
    println!("; case abandoned-root\n{}", abandoned.ir()?);
    Ok(())
}
