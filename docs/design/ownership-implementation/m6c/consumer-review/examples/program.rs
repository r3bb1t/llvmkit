//! An external frontend. Each block below uses the same emission methods.
#![forbid(unsafe_code)]
use surface::*;

fn twice<W: Exact, P>(out: &mut Emitter<'_, P>, x: IntValue<W, P>) -> IntValue<W, P> {
    out.int_add(x, x)
}
fn compile<R>(m: &mut Bound<'_, R>, widths: [u32; 2]) -> Result<(), Error> {
    let f = m.add_function::<fn(i32, u32) -> I<32>>("sum")?;
    let (x, y) = f.params();
    let mut entry = f.entry();
    let a = entry.int_add(x, y);
    let b = entry.int_mul(a, 2u32);
    let c = entry.int_add(a, b);
    entry.ret(c);

    let mut wide = m.add_function::<fn(i32) -> u32>("wide")?.entry();
    let (x,) = wide.params();
    let a = wide.zext::<i64>(x);
    let b = wide.zext::<I<137>>(a);
    let double = twice(&mut wide, b);
    let c = wide.trunc::<i32>(double);
    wide.ret(c);

    let mut dyn_math = m.add_function::<fn(i64, i64) -> i64>("dyn_math")?.entry();
    let (x, y) = dyn_math.params();
    let left = dyn_math.zext_to(x, widths[0])?;
    let right = dyn_math.zext_to(y, widths[1])?;
    let pair = dyn_math.match_width(left, right)?;
    let result = pair.with(|a, b| {
        let mut reg = dyn_math.initialized(a);
        for _ in 0..3 {
            let t = twice(&mut dyn_math, reg.read());
            reg.assign(dyn_math.int_add(t, b));
        }
        dyn_math.back_to_i64(reg.read())
    });
    dyn_math.ret(result);

    let mut fresh = m.fresh::<fn() -> i32>().entry();
    let x = fresh.int_add(40i32, 2u32);
    fresh.ret(x);
    Ok(())
}
fn main() -> Result<(), Error> {
    let mut first = Module::new()?;
    {
        bind_module!(m = &mut first);
        compile(&mut m, [137, 137])?;
    }
    let mut other = Module::new()?;
    other.scope(|mut m| compile(&mut m, [137, 137]))?;
    assert_eq!(first.ir()?, other.ir()?);
    print!("{}", first.ir()?);
    Ok(())
}
