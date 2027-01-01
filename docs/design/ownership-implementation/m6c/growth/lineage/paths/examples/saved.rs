//! The ordinary caller remembers only a definition. The experiment may cache internally.
#![forbid(unsafe_code)]
use lineage::{Plain, bind_graph};
use llvmkit_ir::{BuilderError, IrError, IrResult};

fn main() -> IrResult<()> {
    let mut ir = Plain::declare()?.with_ssa().map_err(|(_, e)| e)?;
    let (a, b, saved, base) = {
        bind_graph!(g = &mut ir);
        let entry = g.label("entry")?;
        let source = g.label("source")?;
        let a = g.label("a")?;
        let b = g.label("b")?;
        let x = g.var("x")?;
        let mut start = g.block(entry)?;
        start.set(x, start.argument())?;
        start.br(source)?;
        let mut s = g.block(source)?;
        let variable = s.read(x)?;
        let saved = s.retain(variable)?;
        let n = s.argument();
        s.branch_if_eq(n, 1, a, b)?;
        g.seal(a)?;
        g.seal(b)?;
        let mut first = g.block(a)?;
        let original = first.resolve_ssa(saved)?;
        assert!(!original.redirected);
        let one = first.increment(original.value)?;
        let base = first.retain(one)?;
        g.seal(source)?; // Removes the original PHI, keeps the admitted relation.
        (a, b, saved, base)
    };
    ir.scope(|g| {
        let mut first = g.block(a)?;
        let current = first.resolve_ssa(saved)?;
        assert!(current.redirected);
        let local = first.resolve_ssa(base)?.value;
        let result = first.int_add(local, current.value)?;
        first.ret(result)
    })?;
    let before = ir.prefix();
    ir.scope(|g| {
        let mut other = g.block(b)?;
        assert!(matches!(
            other.resolve_ssa(base),
            Err(IrError::Builder(BuilderError::OperandUnavailable))
        ));
        Ok(())
    })?;
    assert_eq!(before, ir.prefix());
    ir.scope(|g| {
        let mut other = g.block(b)?;
        let saved = other.resolve_ssa(saved)?;
        assert!(saved.redirected);
        other.ret(saved.value)
    })?;
    println!("{}", ir.verified()?);
    Ok(())
}
