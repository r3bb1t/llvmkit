//! Loop-carried current/next rewards swap places. No retained definition tokens.
#![forbid(unsafe_code)]
use lineage::{Block, Graph, Label, Var, bind_graph};
use llvmkit_ir::IrResult;

#[derive(Clone, Copy)]
struct State {
    outer: Var,
    inner: Var,
    current: Var,
    next: Var,
    total: Var,
    unit: Var,
}

fn score(b: &mut Block<'_, '_, '_>, s: State) -> IrResult<()> {
    let prev = b.read(s.total)?;
    let reward = b.read(s.current)?;
    let unit = b.read(s.unit)?;
    let line = b.int_add(reward, unit)?;
    let sum = b.int_add(prev, line)?;
    b.set(s.total, sum)
}

fn late(mut b: Block<'_, '_, '_>, s: State, header: Label, bonus: i32) -> IrResult<()> {
    b.set_literal(s.current, bonus)?;
    b.br(header)
}

fn main() -> IrResult<()> {
    let mode = std::env::args().nth(1);
    let early = mode.as_deref() == Some("early");
    let (other, amount) = if mode.as_deref() == Some("same") {
        (2, 2)
    } else {
        (5, 4)
    };
    let mut graph = Graph::new()?;
    let (s, header, inner, latch, exit, bonus) = {
        bind_graph!(g = &mut graph);
        let entry = g.label("entry")?;
        let bonus = g.label("bonus")?;
        let header = g.label("outer")?;
        let inner = g.label("inner")?;
        let latch = g.label("latch")?;
        let exit = g.label("exit")?;
        let s = State {
            outer: g.var("row")?,
            inner: g.var("column")?,
            current: g.var("current")?,
            next: g.var("following")?,
            total: g.var("total")?,
            unit: g.var("unit")?,
        };
        let mut b = g.block(entry)?;
        for (var, n) in [
            (s.outer, 0),
            (s.current, 2),
            (s.next, other),
            (s.total, 0),
            (s.unit, 1),
        ] {
            b.set_literal(var, n)?;
        }
        let count = b.argument();
        b.branch_if_eq(count, 1, header, bonus)?;
        g.seal(bonus)?;
        if early {
            late(g.block(bonus)?, s, header, amount)?;
        }
        let mut b = g.block(header)?;
        // Force incomplete PHIs before the two loop backedges.
        for var in [s.current, s.next, s.total, s.unit, s.outer] {
            b.read(var)?;
        }
        b.set_literal(s.inner, 0)?;
        b.br(inner)?;
        (s, header, inner, latch, exit, bonus)
    };
    graph.scope(|g| {
        let mut b = g.block(inner)?;
        score(&mut b, s)?;
        let j = b.read(s.inner)?;
        let j = b.increment(j)?;
        b.set(s.inner, j)?;
        let limit = b.argument();
        b.loop_until(j, limit, inner, latch)?;
        g.seal(inner)?;
        g.seal(latch)?;
        let mut b = g.block(latch)?;
        let a = b.read(s.current)?;
        let z = b.read(s.next)?;
        b.set(s.current, z)?;
        b.set(s.next, a)?;
        let i = b.read(s.outer)?;
        let i = b.increment(i)?;
        b.set(s.outer, i)?;
        let limit = b.argument();
        b.loop_until(i, limit, header, exit)?;
        g.seal(exit)?;
        let mut b = g.block(exit)?;
        let value = b.read(s.total)?;
        b.ret(value)
    })?;
    // The exit already has a return. One permitted path to outer is still missing.
    graph.scope(|g| {
        if !early {
            late(g.block(bonus)?, s, header, amount)?;
        }
        g.seal(header)
    })?;
    println!("{}", graph.verified()?);
    Ok(())
}
