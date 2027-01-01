//! An incoming edge has a source. The same value need not dominate loop exit.
#![forbid(unsafe_code)]
use lineage::{Definition, Label, Plain, Var, bind_graph};
use llvmkit_ir::{BuilderError, IrError, IrResult};

#[derive(Clone, Copy)]
struct Loop {
    header: Label,
    body: Label,
    latch: Label,
    exit: Label,
    row: Var,
    total: Var,
    start: Definition,
    previous: Definition,
}

fn main() -> IrResult<()> {
    let repeat = std::env::args().nth(1).unwrap();
    let mut ir = Plain::declare()?.with_ssa().map_err(|(_, e)| e)?;
    let plan = {
        bind_graph!(g = &mut ir);
        let entry = g.label("entry")?;
        let pre = g.label("pre")?;
        let header = g.label("header")?;
        let body = g.label("body")?;
        let latch = g.label("latch")?;
        let exit = g.label("exit")?;
        let row = g.var("row")?;
        let total = g.var("total")?;
        g.block(entry)?.br(pre)?;
        g.seal(pre)?;
        let mut b = g.block(pre)?;
        let init = b.increment(b.argument())?;
        let start = b.retain(init)?;
        b.set(total, init)?;
        b.set_literal(row, 0)?;
        b.br(header)?;
        let mut b = g.block(header)?;
        let i = b.read(row)?;
        let previous = b.read(total)?;
        let previous = b.retain(previous)?;
        let bound = b.argument();
        b.loop_until(i, bound, body, exit)?;
        g.seal(body)?;
        g.seal(exit)?;
        Loop {
            header,
            body,
            latch,
            exit,
            row,
            total,
            start,
            previous,
        }
    };
    let p = plan;
    let original = ir.prefix();
    ir.scope(|g| {
        // Exit is closed. Header can still acquire a bypass around pre.
        assert!(matches!(
            g.block(p.exit)?.resolve_ssa(p.start),
            Err(IrError::Builder(BuilderError::OperandUnavailable))
        ));
        Ok(())
    })?;
    assert_eq!(original, ir.prefix());
    let saved = ir.scope(|g| {
        let mut b = g.block(p.body)?;
        // Header itself can stay open. Every path to body crosses it.
        let current = b.resolve_ssa(p.previous)?.value;
        let next = b.increment(current)?;
        let outgoing = b.retain(next)?;
        let i = b.read(p.row)?;
        let i = b.increment(i)?;
        b.set(p.row, i)?;
        b.br(p.latch)?;
        g.seal(p.latch)?;
        Ok(outgoing)
    })?;
    ir.scope(|g| {
        let mut b = g.block(p.latch)?;
        let value = b.resolve_ssa(saved)?.value;
        // Legal on latch -> header. The old entry edge still supplies init.
        b.set(p.total, value)?;
        b.br(p.header)?;
        g.seal(p.header)
    })?;
    let before = ir.prefix();
    ir.scope(|g| {
        assert!(matches!(
            g.block(p.exit)?.resolve_ssa(saved),
            Err(IrError::Builder(BuilderError::OperandUnavailable))
        ));
        Ok(())
    })?;
    assert_eq!(before, ir.prefix());

    eprintln!("BEGIN");
    let proof = ir.scope(|g| {
        let mut b = g.block(p.exit)?;
        let (initial, proof) = b.admit(p.start)?;
        let _ = b.increment(initial)?;
        if repeat == "local" {
            for _ in 1..8 {
                let _ = b.increment(initial)?;
            }
        }
        Ok(proof)
    })?;
    if repeat != "local" {
        for _ in 1..8 {
            ir.scope(|g| {
                let mut b = g.block(p.exit)?;
                let initial = if repeat == "witness" {
                    b.reuse(proof)?
                } else {
                    b.resolve_ssa(p.start)?.value
                };
                let _ = b.increment(initial)?;
                Ok(())
            })?;
        }
    }
    eprintln!("END");
    ir.scope(|g| {
        let mut b = g.block(p.exit)?;
        let final_total = b.resolve_ssa(p.previous)?.value;
        let initial = b.reuse(proof)?;
        let result = b.int_add(final_total, initial)?;
        b.ret(result)
    })?;
    println!("{}", ir.verified()?);
    Ok(())
}
