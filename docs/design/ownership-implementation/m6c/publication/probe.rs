//! Downstream consumer of the fault-instrumented mixed construction copy.
#![forbid(unsafe_code)]
use bodies::*;
use llvmkit_ir::{IrError, IrResult};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn cut<T>(f: impl FnOnce() -> T) {
    match catch_unwind(AssertUnwindSafe(f)) {
        Err(p) => assert_eq!(p.downcast_ref::<&str>(), Some(&"fault")),
        Ok(_) => panic!("missing fault"),
    }
}

fn main() -> IrResult<()> {
    let phase = std::env::var("FAULT").unwrap();
    if phase == "phi" {
        return edges();
    }
    if phase == "closure" {
        return indirect(true, Some(std::env::var("ORDER").unwrap()));
    }
    if phase == "early" {
        if std::env::var_os("INDIRECT").is_some() {
            indirect(false, None)?;
            return indirect(true, None);
        }
        return early();
    }
    let mut s = Session::new()?;
    let entry = s.plain("entry")?;
    let first = s.at(entry, |mut b| {
        let v = b.int_add(b.argument(), 1)?;
        let saved = b.retain(v)?;
        // Forgetting a public loan must not commit, cancel or complete anything.
        std::mem::forget(b);
        Ok(saved)
    })?;
    if phase == "names" {
        // Occupy add, add1 and add0 under the reduced mask.
        s.inject("names");
        s.at(entry, |mut b| {
            let x = b.resolve(first)?;
            b.int_add(x, 2)?;
            b.int_add(x, 3)?;
            Ok(())
        })?;
    }
    s.inject(&phase);
    match phase.as_str() {
        "forget" => {
            s.forget_edit()?;
            assert!(matches!(s.snapshot(), Err(IrError::MutationInterrupted)));
            assert!(s.at(entry, |_| Ok(())).is_err());
            assert!(s.verified().is_err());
            return Ok(());
        }
        "claim" => {
            let before = s.snapshot()?;
            assert!(matches!(
                s.at(entry, |_| Ok(())),
                Err(IrError::SsaIdentityExhausted)
            ));
            assert_eq!(before, s.snapshot()?);
            return Ok(());
        }
        "constant-use" | "constant-key" => {
            cut(|| s.aggregate());
            s.leaf();
            assert!(matches!(s.snapshot(), Err(IrError::MutationInterrupted)));
            assert!(s.at(entry, |_| Ok(())).is_err());
            return Ok(());
        }
        "leaf" => {
            let before = s.snapshot()?;
            let (types, values) = s.counts();
            cut(|| s.leaf());
            assert_eq!(s.counts(), (types + 1, values));
            s.leaf();
            assert_eq!(s.counts(), (types + 2, values + 1));
            assert_eq!(before, s.snapshot()?);
        }
        _ => {}
    }
    let mut f = s.function();
    generativity::make_guard!(id);
    let mut b = f.block(entry, id)?;
    let x = b.resolve(first)?;
    match phase.as_str() {
        "revision" => {
            let before = b.snapshot()?;
            let result = b.unnamed();
            assert!(
                matches!(result, Err(IrError::EditRevisionExhausted)),
                "{result:?}"
            );
            assert_eq!(before, b.snapshot()?);
            // No instruction or name to publish for a folded result.
            b.literal()?;
            assert_eq!(before, b.snapshot()?);
            return Ok(());
        }
        "names" => {
            let before = b.snapshot()?;
            let Err(e) = b.int_add(x, 9) else {
                panic!("expected name refusal")
            };
            assert!(
                format!("{e:?}").contains("InstructionNameExhausted"),
                "{e:?}"
            );
            assert_eq!(before, b.snapshot()?);
            b.unnamed()?;
        }
        "completed" => {
            cut(|| b.int_add(x, 13));
            assert!(b.snapshot()?.contains("13"));
        }
        "leaf" | "normal" => {}
        _ => {
            cut(|| b.int_add(x, x));
            // Catch inside the visit and try the same live writer.
            assert!(matches!(b.snapshot(), Err(IrError::MutationInterrupted)));
            assert!(matches!(b.unnamed(), Err(IrError::MutationInterrupted)));
            assert!(matches!(b.literal(), Err(IrError::MutationInterrupted)));
            drop(b);
            drop(f);
            assert!(s.verified().is_err());
            assert!(s.at(entry, |_| Ok(())).is_err());
            return Ok(());
        }
    }
    let out = b.mul(x, 3)?;
    b.ret(out)?;
    drop(f);
    let ir = s.verified()?;
    assert_eq!(
        ir.matches(" = add ").count(),
        match phase.as_str() {
            "completed" => 2,
            "names" => 4,
            _ => 1,
        }
    );
    print!("{ir}");
    Ok(())
}

// A pending read two blocks away from the destination that is too wide.
fn indirect(preflight: bool, order: Option<String>) -> IrResult<()> {
    let mut t = Session::new()?;
    t.inject("early");
    let entry = t.plain("entry")?;
    let left = t.plain("left")?;
    let right = t.plain("right")?;
    let wide = t.plain("wide")?;
    let exit = t.plain("exit")?;
    let v = t.variable("fee")?;
    t.at(entry, |mut b| {
        let z = b.int_add(b.argument(), -1)?;
        b.if_zero(z, left, right)
    })?;
    t.at(left, |mut b| {
        let n = b.argument();
        b.assign(v, n)?;
        b.if_zero(n, wide, wide)
    })?;
    t.at(right, |mut b| {
        let y = b.int_add(b.argument(), 1)?;
        b.assign(v, y)?;
        b.br(wide)
    })?;
    if order.as_deref() == Some("read") {
        t.at(wide, |b| b.br(exit))?;
        t.at(exit, |mut b| {
            let prefix = b.snapshot()?;
            assert!(matches!(
                b.use_var(v),
                Err(IrError::TooManyInstructionOperands { .. })
            ));
            assert_eq!(prefix, b.snapshot()?);
            let z = b.int_add(b.argument(), 20)?;
            b.ret(z)
        })?;
        t.seal(wide)?;
        t.seal(exit)?;
        print!("{}", t.verified()?);
        return Ok(());
    }
    t.at(exit, |mut b| {
        let v = b.use_var(v)?;
        b.ret(v)
    })?;
    if order.as_deref() == Some("edge") {
        let prefix = t.at(wide, |b| {
            let prefix = b.snapshot()?;
            assert!(matches!(
                b.br(exit),
                Err(IrError::TooManyInstructionOperands { .. })
            ));
            Ok(prefix)
        })?;
        assert_eq!(prefix, t.snapshot()?);
    }
    t.at(wide, |mut b| {
        if preflight && order.is_none() {
            // Stand-in for propagating the exit's demand before the edge.
            let prefix = b.snapshot()?;
            assert!(matches!(
                b.use_var(v),
                Err(IrError::TooManyInstructionOperands { .. })
            ));
            assert_eq!(prefix, b.snapshot()?);
        }
        if preflight {
            // Independent, explicit consumer decision after the refusal.
            let y = b.int_add(b.argument(), 10)?;
            b.assign(v, y)?;
        }
        b.br(exit)
    })?;
    if preflight {
        t.seal(wide)?;
        t.seal(exit)?;
        print!("{}", t.verified()?);
    } else {
        for _ in 0..2 {
            assert!(matches!(
                t.seal(exit),
                Err(IrError::TooManyInstructionOperands { .. })
            ));
        }
        assert!(t.verified().is_err());
    }
    Ok(())
}

// Both orders of learning that an incoming occurrence needs PHI space.
fn early() -> IrResult<()> {
    for pending in [false, true] {
        let mut t = Session::new()?;
        t.inject("early");
        let entry = t.plain("entry")?;
        let left = t.plain("left")?;
        let right = t.plain("right")?;
        let join = t.plain("join")?;
        let v = t.variable("total")?;
        t.at(entry, |mut b| {
            let z = b.int_add(b.argument(), -1)?;
            b.if_zero(z, left, right)
        })?;
        if pending {
            t.at(join, |mut b| {
                let x = b.use_var(v)?;
                b.ret(x)
            })?;
        }
        t.at(left, |mut b| {
            let n = b.argument();
            b.assign(v, n)?;
            b.if_zero(n, join, join)
        })?;
        let before = t.at(right, |mut b| {
            let y = b.int_add(b.argument(), 1)?;
            b.assign(v, y)?;
            let before = b.snapshot()?;
            let result = b.br(join);
            if pending {
                assert!(matches!(
                    result,
                    Err(IrError::TooManyInstructionOperands { .. })
                ));
            } else {
                result?;
            }
            Ok(before)
        })?;
        if pending {
            assert_eq!(before, t.snapshot()?);
            // The caller deliberately chooses another terminator after refusal.
            t.at(right, |mut b| {
                let x = b.use_var(v)?;
                b.ret(x)
            })?;
        } else {
            t.at(join, |mut b| {
                let before = b.snapshot()?;
                assert!(matches!(
                    b.use_var(v),
                    Err(IrError::TooManyInstructionOperands { .. })
                ));
                assert_eq!(before, b.snapshot()?);
                let x = b.argument();
                b.ret(x)
            })?;
        }
        t.seal(join)?;
        let ir = t.verified()?;
        assert!(!ir.contains(" = phi "));
        if pending {
            print!("{ir}");
        } else {
            eprint!("{ir}");
        }
    }
    Ok(())
}

// Restrict only the modelled PHI capacity to two, retaining the real checks.
fn edges() -> IrResult<()> {
    let mut s = Session::new()?;
    let entry = s.plain("entry")?;
    let target = s.target("target")?;
    s.inject("phi");
    s.at(entry, |mut b| {
        let n = b.argument();
        let k = b.int_add(n, 2)?;
        let edge = target.call((n, k));
        let before = b.snapshot()?;
        let err = b.switch(n, edge, &[(1, edge), (2, edge)]);
        assert!(matches!(
            err,
            Err(IrError::TooManyInstructionOperands { .. })
        ));
        Ok(before)
    })
    .and_then(|before| {
        assert_eq!(s.snapshot()?, before);
        Ok(())
    })?;
    s.at(entry, |b| {
        let n = b.argument();
        let edge = target.call((n, n));
        b.switch(n, edge, &[(1, edge)])
    })?;
    s.at(target, |mut b| {
        let (a, c) = b.params(target)?;
        let r = b.int_add(a, c)?;
        b.ret(r)
    })?;
    s.seal(target)?;
    let ir = s.verified()?;

    let mut t = Session::new()?;
    let entry = t.plain("entry")?;
    let left = t.plain("left")?;
    let right = t.plain("right")?;
    let join = t.plain("join")?;
    let v = t.variable("total")?;
    t.at(entry, |b| {
        let a = b.argument();
        b.if_zero(a, left, right)
    })?;
    t.at(join, |mut b| {
        let y = b.use_var(v)?;
        b.ret(y)
    })?;
    t.at(left, |mut b| {
        let n = b.argument();
        b.assign(v, n)?;
        b.if_zero(n, join, join)
    })?;
    t.at(right, |mut b| {
        let y = b.int_add(b.argument(), 1)?;
        b.assign(v, y)?;
        b.br(join)
    })?;
    for _ in 0..2 {
        assert!(matches!(
            t.seal(join),
            Err(IrError::TooManyInstructionOperands { .. })
        ));
    }
    assert!(t.verified().is_err());
    print!("{ir}");
    Ok(())
}
