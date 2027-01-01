//! External consumer of the disposable positions lab.
#![forbid(unsafe_code)]
use bodies::*;
use llvmkit_ir::{IrError, IrResult};
use std::panic::{AssertUnwindSafe, catch_unwind};

macro_rules! bind_pair {
    ($name:ident = $owner:ident, $policy:expr) => {
        generativity::make_guard!(first);
        generativity::make_guard!(second);
        let $name = $owner.bind($policy, first, second)?;
    };
}
fn charge<'d>(b: &mut Emitter<'_, '_, 'd>, x: Word<'d>, fee: i32) -> IrResult<Word<'d>> {
    b.int_add(x, fee)
}
fn pure<T>(
    p: &mut Pair<'_, '_, '_>,
    f: impl FnOnce(&mut Pair<'_, '_, '_>) -> IrResult<T>,
) -> IrResult<T> {
    let before = p.snapshot()?;
    let result = f(p);
    assert_eq!(before, p.snapshot()?);
    result
}
fn cut<T>(f: impl FnOnce() -> IrResult<T>) {
    let Err(payload) = catch_unwind(AssertUnwindSafe(f)) else {
        panic!("fault not reached")
    };
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"cut"));
}

fn build(mut p: Pair<'_, '_, '_>, v: Vars, unequal: bool, fault: &str) -> IrResult<()> {
    use Status::*;
    eprintln!("start {:?}", p.counts()?);
    assert_eq!(pure(&mut p, |p| p.first().peek(v.x))?, Missing);
    assert!(matches!(
        pure(&mut p, |p| p.first().peek(v.peer)),
        Err(IrError::SsaForeignVariable)
    ));
    let n = p.first().argument();
    let pre = charge(&mut p.first(), n, 4)?;
    let before = p.snapshot()?;
    let x = p.first().use_var(v.x)?;
    assert_ne!(before, p.snapshot()?);
    let z = p.first().use_var(v.z)?;
    let folded = p.first().folded()?;
    assert_eq!(p.first().inspect(x)?, Pending);
    assert_eq!(p.first().inspect(z)?, Pending);
    assert_eq!(p.first().inspect(pre)?, Exact);
    eprintln!("created {:?}", p.counts()?);
    let first = p.first().int_add(x, 2)?;
    if fault == "incoming" {
        cut(|| p.seal_join());
        let argc = p.second().argument();
        assert!(matches!(
            p.second().int_add(argc, 1),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(p.snapshot(), Err(IrError::MutationInterrupted)));
        return Ok(());
    }
    p.seal_join()?;
    assert_eq!(p.first().inspect(x)?, Complete);
    assert_eq!(p.first().inspect(z)?, Complete);
    eprintln!("sealed {:?}", p.counts()?);
    let argc = p.second().argument();
    let input = charge(&mut p.second(), argc, -1)?;
    if fault == "call" {
        cut(|| p.call_compute(input));
        assert!(matches!(
            p.first().int_add(first, 2),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            p.first().peek(v.x),
            Err(IrError::MutationInterrupted)
        ));
        return Ok(());
    }
    let reply = p.call_compute(input)?;
    p.second().assign(v.peer, reply)?;
    let saved = p.second().use_var(v.peer)?;
    let prior = p.snapshot()?;
    assert_eq!(p.first().inspect(first)?, Exact);
    assert_eq!(p.first().inspect(x)?, Complete);
    assert_eq!(p.second().inspect(saved)?, Exact);
    assert_eq!(prior, p.snapshot()?);
    p.late_edge(v.x, unequal)?;
    assert_eq!(p.first().inspect(x)?, Complete);
    eprintln!("edge {:?}", p.counts()?);
    if fault == "replace" {
        cut(|| p.seal_mid());
        assert!(matches!(
            p.second().int_add(saved, 2),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(p.snapshot(), Err(IrError::MutationInterrupted)));
        return Ok(());
    }
    p.seal_mid()?;
    let wanted = if unequal { Complete } else { Redirected };
    let prior = p.snapshot()?;
    for _ in 0..3 {
        assert_eq!(p.first().inspect(x)?, wanted);
        assert_eq!(p.first().inspect(z)?, Complete);
        assert_eq!(p.first().inspect(pre)?, Exact);
        assert_eq!(p.first().inspect(first)?, Exact);
        assert_eq!(p.first().inspect(folded)?, Exact);
        assert_eq!(p.second().inspect(saved)?, Exact);
    }
    assert_eq!(prior, p.snapshot()?);
    eprintln!("settled {:?}", p.counts()?);
    // Reassignment must not retarget an earlier read.
    p.first().assign(v.x, pre)?;
    assert_eq!(pure(&mut p, |p| p.first().peek(v.x))?, Exact);
    let new = p.first().use_var(v.x)?;
    let mut compute = p.first();
    let twice = compute.int_add(first, x)?;
    let mut subtotal_x = twice;
    let pattern = std::env::args().nth(4).unwrap_or_default();
    if !pattern.is_empty() {
        for i in 0..8 {
            let item = if pattern == "stripe" && i % 2 == 1 {
                z
            } else {
                x
            };
            subtotal_x = compute.int_add(subtotal_x, item)?;
        }
    }
    let taxed = compute.int_add(subtotal_x, z)?;
    let subtotal = compute.int_add(taxed, new)?;
    let due = compute.int_add(subtotal, folded)?;
    let mut main = p.ret_first(due)?;
    let final_value = charge(&mut main.emitter(), saved, 3)?;
    main.ret(final_value)
}

fn main() -> IrResult<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let policy = match args[0].as_str() {
        "retained" => Policy::Retain,
        "selective" => Policy::Selective,
        "endpoint" => Policy::Endpoint,
        "checked" => Policy::Recheck,
        _ => panic!("mode"),
    };
    let unequal = args[1] == "unequal";
    let fault = std::env::var("PAIR_CUT").unwrap_or_default();
    let (mut owner, vars) = Session::new()?;
    eprintln!("sizes {:?}", sizes());
    eprintln!("BEGIN");
    if args[2] == "ordinary" {
        bind_pair!(pair = owner, policy);
        build(pair, vars, unequal, &fault)?;
    } else {
        owner.scoped(policy, |pair| build(pair, vars, unequal, &fault))?;
    }
    eprintln!("END");
    if fault.is_empty() {
        println!("{}", owner.verified()?);
    } else {
        assert!(matches!(
            owner.verified(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            owner.scoped(policy, |_| Ok(())),
            Err(IrError::MutationInterrupted)
        ));
        eprintln!("barrier {fault}");
    }
    Ok(())
}
