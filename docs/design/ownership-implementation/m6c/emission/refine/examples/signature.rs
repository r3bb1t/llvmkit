//! Syntax from an external application's perspective.
#![forbid(unsafe_code)]
use refine::*;

type Sum = fn(i64, i64) -> i64;

fn build<'m>(
    module: ModuleBuilder<'m>,
    name: &str,
    cx: &mut Context,
) -> Result<ModuleBuilder<'m>, Error> {
    let f = module.add_function::<Sum>(name)?;
    let mut entry = f.entry(cx);
    let (x, y) = entry.params();
    let result = entry.int_add(x, y);
    Ok(entry.ret(result))
}
fn main() {
    let mut storage = Storage::default();
    let mut cx = Context::try_current().unwrap();
    let mut m = storage.module().unwrap();
    let pending = m.declare::<fn(f64) -> f64>("negative").unwrap();
    let _external = m.declare::<fn(i64)>("report").unwrap();
    let snapshot = m.ir();
    assert!(matches!(
        m.declare::<Sum>("negative"),
        Err(Error::Duplicate)
    ));
    assert!(matches!(m.declare::<Sum>("llvm.invalid"), Err(Error::Name)));
    assert_eq!(snapshot, m.ir());
    let mut foreign = Storage::default();
    assert!(matches!(
        foreign.module().unwrap().define(&pending),
        Err(Error::Foreign)
    ));
    assert!(foreign.module().unwrap().ir().is_empty());

    for name in ["sum", "combine"] {
        m = build(m, name, &mut cx).unwrap();
    }
    m = m.define(&pending).unwrap().with_entry(|mut entry| {
        let (a,) = entry.params();
        let value = entry.fneg(a);
        entry.ret(value)
    });
    m = m
        .add_function::<fn(i64)>("sink")
        .unwrap()
        .with_entry(|entry| entry.ret_void());
    let ir = m.ir();
    assert!(matches!(m.define(&pending), Err(Error::AlreadyDefined)));
    assert_eq!(storage.module().unwrap().ir(), ir);
    println!("; case signatures\n{ir}");
}
