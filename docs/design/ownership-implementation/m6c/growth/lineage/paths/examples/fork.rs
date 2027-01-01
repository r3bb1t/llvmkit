//! An application can snapshot a quote and schedule the two continuations freely.
#![forbid(unsafe_code)]
use lineage::{AtBlock, Block, Definition, Graph, Label, Plain, Var, Word, bind_graph};
use llvmkit_ir::{IrError, IrResult};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fee {
    One,
    Double,
}

#[derive(Clone)]
struct Quote {
    before: Definition,
    amount: Definition,
    adjustments: Vec<Fee>,
}

#[derive(Clone)]
struct Work {
    at: Label,
    quote: Quote,
}

struct Driver {
    ir: Graph,
    rate: Var,
    start: Label,
    join: Label,
    jobs: Vec<Work>,
}

fn charge<'p, 'r>(
    b: &mut Block<'p, '_, 'r>,
    mut x: Word<'p, 'r>,
    adjustments: &[Fee],
) -> IrResult<Word<'p, 'r>> {
    for fee in adjustments {
        x = match fee {
            Fee::One => b.increment(x)?,
            Fee::Double => b.int_add(x, x)?,
        };
    }
    Ok(x)
}

fn begin() -> IrResult<Driver> {
    let mut ir = Plain::declare()?.with_ssa().map_err(|(_, e)| e)?;
    let (rate, start, join, jobs) = {
        bind_graph!(g = &mut ir);
        let entry = g.label("entry")?;
        let start = g.label("quote")?;
        let small = g.label("small")?;
        let large = g.label("large")?;
        let join = g.label("bill")?;
        let rate = g.var("rate")?;
        let mut b = g.block(entry)?;
        b.set(rate, b.argument())?;
        b.br(start)?;
        let mut b = g.block(start)?;
        let raw = b.read(rate)?; // Pending PHI in an open predecessor.
        let base = b.increment(raw)?;
        let mut first = Quote {
            before: b.retain(raw)?,
            amount: b.retain(base)?,
            adjustments: Vec::new(),
        };
        let mut second = first.clone();
        first.adjustments.push(Fee::One);
        second.adjustments.push(Fee::Double);
        assert_eq!(first.adjustments, [Fee::One]);
        let argc = b.argument();
        b.branch_if_eq(argc, 1, small, large)?;
        g.seal(small)?;
        g.seal(large)?;
        (
            rate,
            start,
            join,
            vec![
                Work {
                    at: small,
                    quote: first,
                },
                Work {
                    at: large,
                    quote: second,
                },
            ],
        )
    };
    Ok(Driver {
        ir,
        rate,
        start,
        join,
        jobs,
    })
}

fn assign(d: &mut Driver, work: &Work) -> IrResult<AtBlock> {
    bind_graph!(g = &mut d.ir);
    let mut b = g.block(work.at)?;
    let base = b.resolve_ssa(work.quote.amount)?.value;
    let (_, admitted) = b.admit(work.quote.before)?;
    let updated = charge(&mut b, base, &work.quote.adjustments)?;
    b.set(d.rate, updated)?;
    Ok(admitted)
}

fn resume(d: &mut Driver, at: Label, saved: AtBlock) -> IrResult<Definition> {
    d.ir.scope(|g| {
        let mut b = g.block(at)?;
        let earlier = b.reuse(saved)?;
        let current = b.read(d.rate)?;
        let result = b.int_add(current, earlier)?;
        let specific = b.retain(result)?;
        b.set(d.rate, result)?;
        b.br(d.join)?;
        Ok(specific)
    })
}

fn main() -> IrResult<()> {
    let mut d = begin()?;
    if std::env::args().nth(1).as_deref() == Some("small-first") {
        d.jobs.reverse();
    }
    let first = d.jobs.pop().unwrap();
    let saved = assign(&mut d, &first)?;
    let at = first.at;
    let stale = first.clone();
    let driver_thread = std::thread::current().id();
    // Transfer the entire owner. No shared lock, live block loan or ambient context.
    let (mut d, earlier, saved) = std::thread::spawn(move || {
        assert_ne!(driver_thread, std::thread::current().id());
        d.ir.scope(|g| g.seal(d.start)).unwrap();
        let earlier = resume(&mut d, at, saved).unwrap();
        (d, earlier, saved)
    })
    .join()
    .unwrap();

    let other = d.jobs.pop().unwrap();
    let before = d.ir.prefix();
    assert!(matches!(
        assign(&mut d, &stale),
        Err(IrError::SsaBlockAlreadyFilled { .. })
    ));
    d.ir.scope(|g| {
        let mut b = g.block(other.at)?;
        assert!(matches!(
            b.reuse(saved),
            Err(IrError::Builder(
                llvmkit_ir::BuilderError::OperandUnavailable
            ))
        ));
        assert!(matches!(
            b.resolve_ssa(earlier),
            Err(IrError::Builder(
                llvmkit_ir::BuilderError::OperandUnavailable
            ))
        ));
        let mut b = g.block(d.join)?;
        assert!(matches!(
            b.resolve_ssa(earlier),
            Err(IrError::Builder(
                llvmkit_ir::BuilderError::OperandUnavailable
            ))
        ));
        Ok(())
    })?;
    assert_eq!(before, d.ir.prefix());

    let mut independent = begin()?;
    independent.ir.scope(|g| {
        let mut b = g.block(independent.jobs[0].at)?;
        assert!(matches!(b.reuse(saved), Err(IrError::SsaForeignFunction)));
        assert!(matches!(
            b.resolve_ssa(earlier),
            Err(IrError::SsaForeignFunction)
        ));
        Ok(())
    })?;

    // Build the join's real user before the second incoming edge exists.
    d.ir.scope(|g| {
        let mut b = g.block(d.join)?;
        let merged = b.read(d.rate)?;
        let bill = b.increment(merged)?;
        b.ret(bill)
    })?;
    let pending = assign(&mut d, &other)?;
    resume(&mut d, other.at, pending)?;
    d.ir.scope(|g| g.seal(d.join))?;
    println!("{}", d.ir.verified()?);
    Ok(())
}
