//! A sealed, nontrivial downstream PHI can still disappear.
#![forbid(unsafe_code)]
use lineage::{Graph, bind_graph};
use llvmkit_ir::IrResult;

fn main() -> IrResult<()> {
    let equal = std::env::args().nth(1).as_deref() == Some("equal");
    let mut graph = Graph::new()?;
    {
        bind_graph!(g = &mut graph);
        let entry = g.label("entry")?;
        let split = g.label("split")?;
        let late = g.label("late")?;
        let prices = g.label("prices")?;
        let bill = g.label("bill")?;
        let x = g.var("x")?;
        let mut b = g.block(entry)?;
        b.set_literal(x, 42)?;
        let argc = b.argument();
        b.branch_if_eq(argc, 1, prices, split)?;
        g.seal(split)?;
        let mut b = g.block(split)?;
        b.set_literal(x, 42)?;
        let argc = b.argument();
        b.branch_if_eq(argc, 2, late, bill)?;
        g.seal(late)?;
        let mut p = g.block(prices)?;
        let _ = p.read(x)?;
        p.br(bill)?;
        let saved;
        {
            let mut q = g.block(bill)?;
            let rate = q.read(x)?;
            saved = q.retain(rate)?;
        }
        g.seal(bill)?;
        // Both actual incoming values have been registered. They differ today.
        assert!(!g.block(bill)?.resolve_ssa(saved)?.redirected);
        let mut l = g.block(late)?;
        l.set_literal(x, if equal { 42 } else { 43 })?;
        l.br(prices)?;
        g.seal(prices)?;
        let mut q = g.block(bill)?;
        let current = q.resolve_ssa(saved)?;
        // Sealing another block recursively revisits Q.
        assert_eq!(current.redirected, equal);
        q.ret(current.value)?;
    }
    println!("{}", graph.verified()?);
    Ok(())
}
