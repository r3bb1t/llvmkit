#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;
struct Project;
impl ModuleBrand for Project {}
fn main() -> Result<(), Error> {
    let mut a = Module::<Project>::branded();
    let mut other = Module::<Project>::branded();
    let d = a.declare::<Pair>("same")?;
    assert!(matches!(other.define(&d), Err(Error::Foreign)));
    let mut f = a.define(&d)?;
    let (local, literal) = f.visit(|e| {
        let (x, y) = e.params();
        let sum = e.int_add(x, y);
        let c = e.int_mul(6i64, 7i64);
        (e.id(sum), e.id(c))
    });
    let mut g = other.add_function::<Pair>("same")?;
    g.visit(|e| {
        assert!(matches!(e.admit(&local), Err(Admission::ForeignOwner)));
        assert!(matches!(e.admit(&literal), Err(Admission::ForeignOwner)));
    });
    g.with_entry(|e| {
        let v = e.params().0;
        e.ret(v)
    });
    f.with_entry(|e| {
        let v = e.admit(&local).unwrap();
        e.ret(v)
    });
    a.add_function::<Pair>("later")?.with_entry(|e| {
        assert!(matches!(e.admit(&local), Err(Admission::WrongFunction)));
        let c = e.admit(&literal).unwrap();
        e.ret(c)
    });
    println!("; case named-a\n{}", a.ir()?);
    println!("; case named-b\n{}", other.ir()?);
    Ok(())
}
