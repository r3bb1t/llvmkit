//! Observing a module with one missing body must not silently seal another.
#![forbid(unsafe_code)]
use bodies::Unit;
use llvmkit_ir::IrResult;

fn main() -> IrResult<()> {
    let mut unit = Unit::new()?.with_ssa();
    let main = unit.declare("main")?;
    let called = unit.declare("identity")?;
    let a = unit.attach(called)?;
    let b = unit.attach(main)?;
    let join = unit.scope(|g| {
        let start = g.label(a, "entry")?;
        let join = g.label(a, "join")?;
        g.block(a, start)?.br(join)?;
        let exit = g.block(a, join)?;
        let x = exit.argument();
        exit.ret(x)?;
        Ok(join)
    })?;
    // The dependency already has valid printed IR, though join is still open.
    // The other function still owes an entry.
    let before = unit.prefix();
    assert!(unit.audit().is_err());
    assert_eq!(before, unit.prefix());
    unit.scope(|g| {
        let at = g.label(b, "entry")?;
        let target = g.target(called)?;
        let mut entry = g.block(b, at)?;
        let x = entry.argument();
        let same = entry.call(target, x)?;
        entry.ret(same)
    })?;
    // The graph is structurally valid. That still grants no permission to close join.
    let valid = unit.audit()?;
    unit.scope(|g| g.seal(a, join))?;
    assert_eq!(unit.audit()?, valid);
    println!("{valid}");
    Ok(())
}
