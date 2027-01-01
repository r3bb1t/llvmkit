#![forbid(unsafe_code)]
use surface::*;
type Sum = fn(i32, u32) -> I<32>;
const NAME: Name<'static> = match Name::new("decl") {
    Ok(value) => value,
    Err(_) => panic!("invalid literal name"),
};
fn source<R>(m: &mut Bound<'_, R>) -> Result<Declaration<Sum>, Error> {
    let d = m.declare::<Sum>("decl")?;
    assert!(matches!(m.vacant(NAME), Err(Error::Collision)));
    assert!(matches!(
        m.add_function::<Sum>("decl"),
        Err(Error::Collision)
    ));
    assert!(matches!(
        m.add_function::<Sum>("llvm.bad"),
        Err(Error::Reserved)
    ));
    assert!(matches!(
        m.add_function::<Sum>("a\0b"),
        Err(Error::InvalidName)
    ));
    assert!(matches!(m.add_function::<Sum>(""), Err(Error::InvalidName)));
    assert!(matches!(
        m.lookup::<fn(i64) -> i32>("decl"),
        Err(Error::Signature)
    ));
    assert!(matches!(m.lookup::<Sum>("missing"), Err(Error::Absent)));
    let _ = m.lookup::<fn(u32, i32) -> u32>("decl")?;
    let mut entry = m.define(&d)?.entry();
    let (a, b) = entry.params();
    let result = entry.int_add(a, b);
    let id = result.id();
    entry.ret(result);
    assert!(matches!(m.define(&d), Err(Error::Defined)));
    let mut other = m.fresh::<fn(i64) -> i64>().entry();
    assert!(matches!(other.admit(id), Err(Error::Foreign)));
    let (v,) = other.params();
    let key = v.id();
    let same = other.admit(key)?;
    let value = other.int_add(same, -1i64);
    other.ret(value);
    Ok(d)
}
fn main() -> Result<(), Error> {
    let mut owner = Module::new()?;
    let key = owner.scope(|mut m| source(&mut m))?;
    assert_eq!(owner.counts(), (2, 4, 2));
    let mut other = Module::new()?;
    other.scope(|mut m| {
        assert!(matches!(m.define(&key), Err(Error::Foreign)));
        let slot = m.vacant(NAME)?;
        let block = slot.function::<Sum>().entry();
        std::mem::forget(block);
        Ok::<_, Error>(())
    })?;
    assert!(matches!(other.ir(), Err(Error::Incomplete)));
    print!("{}", owner.ir()?);
    Ok(())
}
