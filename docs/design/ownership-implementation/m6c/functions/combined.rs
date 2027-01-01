//! Private integration caller. No edge or bookkeeping access outside the adapter.
#![forbid(unsafe_code)]
use bodies::{Unit, bind_unit};
use llvmkit_ir::{IrError, IrResult};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn interrupted<T>(f: impl FnOnce() -> IrResult<T>) {
    let Err(payload) = catch_unwind(AssertUnwindSafe(f)) else {
        panic!("missing interruption")
    };
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"cut"));
}

fn main() -> IrResult<()> {
    let mode = std::env::args().nth(1).unwrap();
    let mut unit = Unit::new()?.with_ssa();
    let peer = unit.declare("compute")?;
    let main = unit.declare("main")?;
    let a = unit.attach(peer)?;
    let b = unit.attach(main)?;
    if mode == "call" {
        // An unrelated missing entry must not hide an interrupted publication.
        let waiting = unit.declare("waiting")?;
        unit.attach(waiting)?;
    }
    let (entry, left, right, join, input, out, partial) = unit.scope(|g| {
        Ok((
            g.label(a, "entry")?,
            g.label(a, "left")?,
            g.label(a, "right")?,
            g.label(a, "join")?,
            g.label(b, "entry")?,
            g.variable(a, "out")?,
            g.variable(b, "partial")?,
        ))
    })?;
    {
        bind_unit!(root = &mut unit);
        root.block(a, entry)?.if_zero(left, right)?;
        root.seal(a, left)?;
        root.seal(a, right)?;
        let mut side = root.block(a, left)?;
        side.set(out, side.argument())?;
        side.br(join)?;
    }
    let captures = unit.scope(|g| {
        let target = g.target(peer)?;
        let (p, [f, h]) = g.split([a, b])?;
        f.at(join, |mut x| {
            h.at(input, |mut y| {
                let open = x.emit(p)?.read(out)?;
                let saved = x.emit(p)?.save(open)?;
                assert!(y.emit(p)?.follow(saved).is_err());
                let argc = y.emit(p)?.argument();
                let n = y.emit(p)?.add(argc, -1)?;
                if mode == "call" {
                    interrupted(|| y.emit(p)?.call(target, n));
                    assert!(matches!(x.emit(p), Err(IrError::MutationInterrupted)));
                    return Ok(None);
                }
                let answer = y.emit(p)?.call(target, n)?;
                y.emit(p)?.set(partial, answer)?;
                let computed = x.emit(p)?.add(open, 2)?;
                Ok(Some((saved, x.emit(p)?.save(computed)?)))
            })
        })
    })?;
    if let Some((saved, permanent)) = captures {
        unit.scope(|g| {
            let mut last = g.block(a, right)?;
            let n = last.argument();
            let value = if matches!(mode.as_str(), "unequal" | "incoming") {
                last.add(n, 1)?
            } else {
                n
            };
            last.set(out, value)?;
            last.br(join)?;
            if matches!(mode.as_str(), "incoming" | "replace") {
                interrupted(|| g.seal(a, join));
                assert!(matches!(
                    g.block(b, input),
                    Err(IrError::MutationInterrupted)
                ));
                return Ok(());
            }
            g.seal(a, join)?;
            let mut end = g.block(a, join)?;
            let (now, retired) = end.follow(saved)?;
            let (sum, retired_sum) = end.follow(permanent)?;
            assert_eq!(retired, mode == "equal");
            assert!(!retired_sum);
            let final_value = end.plus(now, sum)?;
            end.ret(final_value)?;
            let mut caller = g.block(b, input)?;
            let result = caller.read(partial)?;
            let fee = caller.add(result, 3)?;
            caller.ret(fee)
        })?;
    }
    if matches!(mode.as_str(), "incoming" | "replace" | "call") {
        assert!(matches!(unit.audit(), Err(IrError::MutationInterrupted)));
        assert!(matches!(
            unit.calls_to(peer),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            unit.scope(|g| g.block(b, input).map(drop)),
            Err(IrError::MutationInterrupted)
        ));
        eprintln!("barrier {mode}");
    } else {
        println!("{}", unit.audit()?);
    }
    Ok(())
}
