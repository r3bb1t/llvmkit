#![forbid(unsafe_code)]
use surface::*;
fn main() -> Result<(), Error> {
    let mut owner = Module::new()?;
    {
        bind_module!(m = &mut owner);
        let mut f = m
            .add_function::<fn(Vector<i32, 4>, Vector<u32, 4>, i32) -> I<32>>("lane")?
            .entry();
        let (a, b, i) = f.params();
        let sum = f.vector_add(a, b);
        let runtime = sum.runtime_length();
        let lane = f.extract(&runtime, i);
        f.ret(lane);

        let mut s = m
            .add_function::<fn(Scalable<I<37>, 8>, Scalable<I<37>, 8>) -> Scalable<bool, 8>>(
                "scalable",
            )?
            .entry();
        let (a, b) = s.params();
        let mask = s.vector_eq(a, b);
        s.ret(mask);

        let mut real = m.add_function::<fn(f32, f32) -> f32>("plus")?.entry();
        let (a, b) = real.params();
        let result = real.fadd(a, b);
        real.ret(result);
        m.declare::<fn(f64) -> Half>("half")?;
        m.declare::<fn(BFloat) -> Fp128>("bfloat")?;
        m.declare::<fn(X86Fp80) -> PpcFp128>("ext")?;
    }
    print!("{}", owner.ir()?);
    Ok(())
}
