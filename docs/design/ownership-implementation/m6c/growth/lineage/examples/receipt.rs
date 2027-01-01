//! A queue can retain a particular operand across reassignment and late edges.
#![forbid(unsafe_code)]
use lineage::{Definition, Graph, Label, Var, bind_graph};
use llvmkit_ir::{IrError, IrResult};

#[derive(Clone, Copy)]
struct Work {
    prices: Label,
    late: Label,
    bill: Label,
    rate: Var,
    old: Definition,
    charged: Definition,
}

fn begin(g: &mut Graph) -> IrResult<Work> {
    bind_graph!(root = g);
    let entry = root.label("entry")?;
    let late = root.label("late")?;
    let prices = root.label("prices")?;
    let bill = root.label("bill")?;
    let rate = root.var("rate")?;
    let mut e = root.block(entry)?;
    e.set_literal(rate, 42)?;
    let argc = e.argument();
    e.branch_if_eq(argc, 1, prices, late)?;
    root.seal(late)?;
    let mut p = root.block(prices)?;
    let _ = p.read(rate)?; // Pending upstream PHI.
    p.br(bill)?;
    let mut b = root.block(bill)?;
    let price = b.read(rate)?; // A second, pending PHI.
    let old = b.retain(price)?;
    let plus_one = b.increment(price)?;
    let charged = b.retain(plus_one)?;
    b.set(rate, b.argument())?; // Same declaration and block, different binding.
    Ok(Work {
        prices,
        late,
        bill,
        rate,
        old,
        charged,
    })
}

fn revisit(g: &mut Graph, job: Work, redirect: bool) -> IrResult<()> {
    g.scope(|root| {
        let mut b = root.block(job.bill)?;
        let saved = b.resolve_ssa(job.old)?;
        let charge = b.resolve_ssa(job.charged)?;
        assert_eq!(saved.redirected, redirect);
        assert!(!charge.redirected);
        Ok(())
    })
}

fn main() -> IrResult<()> {
    let mode = std::env::args().nth(1).unwrap();
    let mut graph = Graph::new()?;
    let arg = graph.argument()?;
    let task = begin(&mut graph)?;
    let stale = task;
    let mut queue = vec![(graph, task)];
    let (mut owner, job) = queue.pop().unwrap();
    assert_eq!(owner.argument()?, arg);
    revisit(&mut owner, job, false)?;

    let mut peer = Graph::new()?;
    let peer_job = begin(&mut peer)?;
    assert_ne!(peer.argument()?, arg);
    let before = peer.prefix();
    peer.scope(|r| {
        let mut b = r.block(peer_job.bill)?;
        assert!(matches!(
            b.resolve_ssa(job.old),
            Err(IrError::SsaForeignBlock)
        ));
        assert!(matches!(b.read(job.rate), Err(IrError::SsaForeignVariable)));
        Ok(())
    })?;
    assert_eq!(before, peer.prefix());

    owner.scope(|r| r.seal(job.bill))?;
    revisit(&mut owner, stale, true)?;
    let before = owner.prefix();
    // Sealing bill has not closed prices. A stale snapshot cannot reopen bill.
    owner.scope(|r| {
        assert!(matches!(
            r.block(stale.late)?.br(stale.bill),
            Err(IrError::SsaBranchToSealedBlock { .. })
        ));
        Ok(())
    })?;
    assert_eq!(before, owner.prefix());

    owner.scope(|r| {
        let mut l = r.block(job.late)?;
        l.set_literal(job.rate, if mode == "equal" { 42 } else { 43 })?;
        l.br(job.prices)?;
        r.seal(job.prices)
    })?;
    revisit(&mut owner, stale, true)?;
    owner.scope(|r| {
        let mut b = r.block(job.bill)?;
        let previous = b.resolve_ssa(job.old)?.value;
        let charge = b.resolve_ssa(job.charged)?.value;
        let current = b.read(job.rate)?;
        let subtotal = b.int_add(previous, charge)?;
        let total = b.int_add(subtotal, current)?;
        b.ret(total)
    })?;
    assert_eq!(owner.argument()?, arg);
    eprintln!("variables {}", owner.variable_count());
    println!("{}", owner.verified()?);
    Ok(())
}
