//! A closed destination with an open predecessor. A second path may skip left.
#![forbid(unsafe_code)]
use lineage::{Plain, bind_graph};
use llvmkit_ir::{BuilderError, IrError, IrResult};

fn main() -> IrResult<()> {
    let bypass = std::env::args().nth(1).as_deref() == Some("bypass");
    let mut ir = Plain::declare()?.with_ssa().map_err(|(_, e)| e)?;
    let (price, left_only, exit, bridge, later, fallback) = {
        bind_graph!(g = &mut ir);
        let entry = g.label("entry")?;
        let left = g.label("left")?;
        let later = g.label("later")?;
        let bridge = g.label("bridge")?;
        let exit = g.label("exit")?;
        let fallback = g.label("fallback")?;
        let price = g.var("price")?;
        let b = g.block(entry)?;
        let argc = b.argument();
        b.branch_if_eq(argc, 1, left, later)?;
        g.seal(left)?;
        g.seal(later)?;
        let mut b = g.block(left)?;
        let amount = b.increment(b.argument())?;
        let left_only = b.retain(amount)?;
        b.set(price, amount)?;
        b.br(bridge)?;
        g.block(bridge)?.br(exit)?;
        g.seal(exit)?;
        (price, left_only, exit, bridge, later, fallback)
    };
    let before = ir.prefix();
    ir.scope(|g| {
        let mut b = g.block(exit)?;
        assert!(matches!(
            b.resolve_ssa(left_only),
            Err(IrError::Builder(BuilderError::OperandUnavailable))
        ));
        Ok(())
    })?;
    assert_eq!(before, ir.prefix());
    ir.scope(|g| {
        // Keep the actual definition live in the SSA graph.
        let mut b = g.block(exit)?;
        let x = b.read(price)?;
        let extra = b.increment(x)?;
        let kept = b.retain(extra)?;
        let mut b = g.block(later)?;
        b.set_literal(price, 40)?;
        b.br(if bypass { bridge } else { fallback })?;
        g.seal(bridge)?;
        g.seal(fallback)?;
        let mut b = g.block(fallback)?;
        let n = b.argument();
        let twice = b.int_add(n, n)?;
        b.ret(twice)?;
        let mut b = g.block(exit)?;
        let answer = b.resolve_ssa(kept)?.value;
        if bypass {
            assert!(matches!(
                b.resolve_ssa(left_only),
                Err(IrError::Builder(BuilderError::OperandUnavailable))
            ));
        } else {
            let _eligible_now = b.resolve_ssa(left_only)?;
        }
        b.ret(answer)
    })?;
    println!("{}", ir.verified()?);
    Ok(())
}
