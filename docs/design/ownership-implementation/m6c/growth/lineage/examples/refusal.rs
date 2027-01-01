//! Closing incoming edges can succeed before completing every PHI fails.
#![forbid(unsafe_code)]
use lineage::{Graph, bind_graph};
use llvmkit_ir::{IrError, IrResult};

fn main() -> IrResult<()> {
    let mut graph = Graph::new()?;
    let (join, late) = {
        bind_graph!(g = &mut graph);
        let entry = g.label("entry")?;
        let join = g.label("join")?;
        let late = g.label("late")?;
        let defined = g.var("defined")?;
        let absent = g.var("absent")?;
        let mut start = g.block(entry)?;
        start.set_literal(defined, 42)?;
        let argc = start.argument();
        start.branch_if_eq(argc, 1, join, late)?;
        g.seal(late)?;
        let mut b = g.block(join)?;
        let x = b.read(defined)?;
        let y = b.read(absent)?;
        let sum = b.int_add(x, y)?;
        b.ret(sum)?;
        (join, late)
    };
    let before = graph.prefix();
    assert_eq!(before.matches("phi i32").count(), 2);
    for _ in 0..2 {
        assert!(
            matches!(graph.scope(|g| g.seal(join)), Err(IrError::SsaUseOfUndefinedVariable { variable, .. }) if variable == "absent")
        );
        let after = graph.prefix();
        assert_eq!(after.matches("phi i32").count(), 1);
        assert!(after.contains("add i32 42, %absent"));
        graph.scope(|g| {
            assert!(matches!(
                g.block(join),
                Err(IrError::SsaBlockAlreadyFilled { .. })
            ));
            assert!(matches!(
                g.block(late)?.br(join),
                Err(IrError::SsaBranchToSealedBlock { .. })
            ));
            Ok(())
        })?;
        assert_eq!(after, graph.prefix());
    }
    graph.scope(|g| {
        let b = g.block(late)?;
        let n = b.argument();
        b.ret(n)
    })?;
    assert!(matches!(
        graph.verified(),
        Err(IrError::SsaUseOfUndefinedVariable { .. })
    ));
    eprintln!("retained partial progress, incoming edges closed, completion refused");
    Ok(())
}
