//! A single graph-owned initialized variable. Unrelated ordinary locals are Rust bindings.
#![forbid(unsafe_code)]
use surface::*;
type Sig = fn(i64, i64) -> i64;
fn main() -> Result<(), Error> {
    let mut m = Module::new()?;
    let (d, key) = {
        bind_module!(o = &mut m);
        let d = o.declare::<Sig>("track")?;
        let f = o.define(&d)?;
        let (x, y) = f.params();
        let (mut b, reg) = f.ssa_entry::<i64>(x);
        let old = b.read(&reg);
        let next = b.int_add(old, y);
        b.assign(&reg, next);
        let key = reg.id();
        std::mem::forget(b);
        (d, key)
    };
    m.scope(|mut o| {
        assert!(matches!(o.resume(&d), Err(Error::Unsupported)));
        let other = o.declare::<Sig>("other")?;
        assert!(matches!(o.resume_ssa(&other, &key), Err(Error::Foreign)));
        let (mut b, reg) = o.resume_ssa(&d, &key)?;
        let previous = b.read(&reg);
        let answer = b.int_mul(previous, 2i64);
        b.ret(answer);
        assert!(matches!(o.resume_ssa(&d, &key), Err(Error::Closed)));
        Ok::<_, Error>(())
    })?;
    print!("{}", m.ir()?);
    Ok(())
}
