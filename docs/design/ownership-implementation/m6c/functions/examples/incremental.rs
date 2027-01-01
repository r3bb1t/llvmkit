//! An incremental compiler updates two generated stages before returning either.
#![forbid(unsafe_code)]
use bodies::{Body, Label, Unit, bind_unit};
use llvmkit_ir::IrResult;

// An application plan is freely cloneable. Worker threads never see an IR writer.
#[derive(Clone, Copy)]
struct Stage {
    body: Body,
    entry: Label,
    fee: i32,
}

fn main() -> IrResult<()> {
    let chunks = std::env::args()
        .nth(1)
        .map(|s| s.parse::<usize>().unwrap())
        .unwrap_or(4);
    let mut unit = Unit::new()?.with_ssa();
    let main = unit.declare("main")?;
    let tail = unit.declare("tail")?;
    let rate = unit.constant("rate", 7)?;
    let a = unit.attach(main)?;
    let b = unit.attach(tail)?;
    let (entry, exit, va, vb) = unit.scope(|g| {
        Ok((
            g.label(a, "entry")?,
            g.label(b, "entry")?,
            g.variable(a, "running")?,
            g.variable(b, "running")?,
        ))
    })?;

    let front = Stage {
        body: a,
        entry,
        fee: 2,
    };
    let back = Stage {
        body: b,
        entry: exit,
        fee: 3,
    };
    // Schedule source work on independent threads. Point selection and
    // publication remain with the owner, in deterministic source order.
    let plan = |s: Stage| (s, vec![s.fee; chunks]);
    let ((front, fees), (back, taxes)) = std::thread::scope(|s| {
        let first = s.spawn(|| plan(front));
        let second = s.spawn(|| plan(back));
        (first.join().unwrap(), second.join().unwrap())
    });

    let mut peer = Unit::new()?.with_ssa();
    let other = peer.declare("main")?;
    let alien = peer.attach(other)?;
    let bad_data = peer.constant("rate", 7)?;
    let before = unit.prefix();
    unit.scope(|g| {
        assert!(g.target(other).is_err());
        assert!(g.data(bad_data).is_err());
        assert!(g.split([a, a]).is_err());
        assert!(g.split([alien, b]).is_err());
        assert!(g.block(alien, entry).is_err());
        assert!(g.block(a, exit).is_err());
        let mut block = g.block(a, entry)?;
        assert!(block.set(vb, block.argument()).is_err());
        // Abandon an actual writer. No destructor supplies the missing ret.
        std::mem::forget(block);
        Ok(())
    })?;
    assert_eq!(before, unit.prefix());
    assert!(unit.audit().is_err());

    {
        bind_unit!(root = &mut unit);
        let target = root.target(tail)?;
        let base = root.data(rate)?;
        let (p, [left, right]) = root.split([front.body, back.body])?;
        let extra = left.at(front.entry, |mut x| {
            right.at(back.entry, |mut y| {
                let input = x.emit(p)?.argument();
                let start = y.emit(p)?.argument();
                let mut first = x.emit(p)?.add(input, 1)?;
                let mut second = y.emit(p)?.add(start, 2)?;
                for (&fee, &tax) in fees.iter().zip(&taxes) {
                    first = x.emit(p)?.add(first, fee)?;
                    second = y.emit(p)?.add(second, tax)?;
                }
                x.emit(p)?.set(va, first)?;
                y.emit(p)?.set(vb, second)?;
                let saved = x.emit(p)?.read(va)?;
                let amount = y.emit(p)?.read(vb)?;
                let extra = p.declare("extension")?;
                let value = x.emit(p)?.call(target, saved)?;
                let extended = x.emit(p)?.call(extra, value)?;
                x.ret(p, extended)?;
                y.ret(p, amount)?;
                Ok(extra)
            })
        })?;
        // Now the table can grow. Both module-local observations still work.
        let ext = root.attach(extra)?;
        let label = root.label(ext, "entry")?;
        let mut block = root.block(ext, label)?;
        let input = block.argument();
        let delta = block.load(base)?;
        let sum = block.plus(input, delta)?;
        block.ret(sum)?;
    }
    unit.scope(|g| {
        assert!(g.block(a, entry).is_err());
        assert!(g.block(b, exit).is_err());
        Ok(())
    })?;
    assert_eq!(unit.calls_to(tail)?, 1);
    println!("{}", unit.audit()?);
    Ok(())
}
