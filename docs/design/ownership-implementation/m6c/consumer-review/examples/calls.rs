#![forbid(unsafe_code)]
use surface::*;
type Incr = fn(Ptr<i32>) -> i32;
fn main() -> Result<(), Error> {
    let mut m = Module::new()?;
    m.scope(|mut m| {
        let global = m.fresh_global(40);
        let incr = m.declare::<Incr>("increment")?;
        let mut block = m.add_function::<fn(Ptr) -> i32>("invoke_both")?.entry();
        let (target,) = block.params();
        let counter = block.global(&global)?;
        let callee = block.bind_callee(&incr)?;
        let first = block.call(&callee, (counter,));
        let indirect = target.as_callee::<Incr>();
        let second = block.call(&indirect, (counter,));
        let sum = block.int_add(first, second);
        block.ret(sum);

        let mut b = m.define(&incr)?.entry();
        let (p,) = b.params();
        let x = b.load(p);
        let y = b.int_add(x, 1u32);
        b.store(y, p);
        b.ret(y);

        let mut choose = m
            .add_function::<fn(bool, Ptr<i32>) -> Ptr<u32>>("choose")?
            .entry();
        let (cond, p) = choose.params();
        let null = choose.null::<u32>();
        let folded = choose.select_pointer(cond, p, p);
        let result = choose.select_pointer(cond, folded, null);
        choose.ret(result);
        Ok::<_, Error>(())
    })?;
    print!("{}", m.ir()?);
    Ok(())
}
