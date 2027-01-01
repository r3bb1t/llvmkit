//! Adapted from sealed_single_pred_cycle_read_errors_for_strict_variable.
#![forbid(unsafe_code)]
use lineage::{Graph, bind_graph};
use llvmkit_ir::{IrError, IrResult};

fn main() -> IrResult<()> {
    let mut graph = Graph::new()?;
    {
        bind_graph!(g = &mut graph);
        let entry = g.label("entry")?;
        let a = g.label("a")?;
        let b = g.label("b")?;
        let exit = g.label("exit")?;
        let x = g.var("x")?;
        let start = g.block(entry)?;
        let argc = start.argument();
        start.ret(argc)?;
        let first = g.block(a)?;
        let n = first.argument();
        first.branch_if_eq(n, 1, b, exit)?;
        g.block(b)?.br(a)?;
        for label in [a, b, exit] {
            g.seal(label)?;
        }
        let mut tail = g.block(exit)?;
        assert!(
            matches!(tail.read(x),Err(IrError::SsaUseOfUndefinedVariable{variable,..}) if variable=="x")
        );
        // Test harness supplies a real independent terminator in the dead region.
        let n = tail.argument();
        tail.ret(n)?;
    }
    println!("{}", graph.verified()?);
    Ok(())
}
