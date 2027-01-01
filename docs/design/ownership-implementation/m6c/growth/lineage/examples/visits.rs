//! Count predecessor checks on warm reads, separately from setup and publishing.
#![forbid(unsafe_code)]
use lineage::{Graph, bind_graph};
use llvmkit_ir::IrResult;

fn main() -> IrResult<()> {
    let mode = std::env::args().nth(1).unwrap();
    let mut graph = Graph::new()?;
    let (tail, x) = {
        bind_graph!(g = &mut graph);
        let entry = g.label("entry")?;
        let tail = g.label("tail")?;
        let x = g.var("x")?;
        let mut b = g.block(entry)?;
        b.set(x, b.argument())?;
        b.br(tail)?;
        g.seal(tail)?;
        g.block(tail)?.read(x)?;
        (tail, x)
    };
    eprintln!("BEGIN");
    if mode == "scoped" {
        for _ in 0..8 {
            graph.scope(|g| {
                g.block(tail)?.read(x)?;
                Ok(())
            })?;
        }
    } else {
        bind_graph!(g = &mut graph);
        if mode == "single" {
            let mut b = g.block(tail)?;
            for _ in 0..8 {
                b.read(x)?;
            }
        } else {
            for _ in 0..8 {
                g.block(tail)?.read(x)?;
            }
        }
    }
    eprintln!("END");
    graph.scope(|g| {
        let mut b = g.block(tail)?;
        let value = b.read(x)?;
        b.ret(value)
    })?;
    println!("{}", graph.verified()?);
    Ok(())
}
