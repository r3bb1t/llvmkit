//! One root for modules owned by a driver. Explicit context comparison.
#![forbid(unsafe_code)]
use roots::{explicit::Context, *};
type Sum = fn(i64, i64) -> i64;
fn define(owner: &mut Module, cx: &mut Context<impl Sized>, name: &str) -> Result<(), Error> {
    let mut entry = owner.add_function::<Sum>(name)?.entry(cx);
    let (x, y) = entry.params();
    let v = entry.int_add(x, y);
    entry.ret(v);
    Ok(())
}
fn main() -> Result<(), Error> {
    let mut owners: Vec<Module> = (0..3).map(|_| Module::new()).collect();
    Context::scope(|mut cx| {
        for m in &mut owners {
            for name in ["sum", "again"] {
                define(m, &mut cx, name)?;
            }
        }
        let (mut left, mut right) = cx.split();
        let (a, b) = owners.split_at_mut(1);
        let mut x = a[0].add_function::<Sum>("parallel")?.entry(&mut left);
        let mut y = b[0].add_function::<Sum>("parallel")?.entry(&mut right);
        let (i, j) = x.params();
        let one = x.int_add(i, j);
        let (i, j) = y.params();
        let two = y.int_mul(i, j);
        x.ret(one);
        y.ret(two);
        Ok::<_, Error>(())
    })?;
    for (i, m) in owners.iter_mut().enumerate() {
        println!("; case driver-{i}\n{}", m.ir()?);
    }
    Ok(())
}
