//! Ordinary and scoped external consumer of the disposable laboratory.
#![forbid(unsafe_code)]
use bodies::*;
use llvmkit_ir::IrResult;

macro_rules! open {
    ($b:ident = $s:ident,$label:expr) => {
        let mut function = $s.function();
        generativity::make_guard!(origin);
        let $b = function.block($label, origin)?;
    };
}
fn charge<'d>(b: &mut Block<'_, '_, 'd>, x: Word<'d>, fee: i32) -> IrResult<Word<'d>> {
    b.int_add(x, fee)
}
#[derive(Clone, Copy)]
struct Work {
    join: Target,
    x: Var,
    z: Var,
}
#[derive(Clone, Copy)]
struct Readings {
    x: Saved,
    z: Saved,
    first: Saved,
    pre: Saved,
}

fn start_join(mut b: Block<'_, '_, '_>, w: Work) -> IrResult<Readings> {
    let (a, fee) = b.params(w.join)?;
    let pre = charge(&mut b, fee, 1)?;
    let x = b.use_var(w.x)?;
    let first = b.int_add(a, x)?;
    let z = b.use_var(w.z)?;
    Ok(Readings {
        x: b.retain(x)?,
        z: b.retain(z)?,
        first: b.retain(first)?,
        pre: b.retain(pre)?,
    })
}

fn observe(
    s: &Session,
    t: Target,
    k: usize,
    auto: &[usize],
    pending: usize,
    closed: bool,
    redirects: usize,
) -> IrResult<()> {
    let before = s.snapshot()?;
    let state = s.inspect(t)?;
    assert_eq!(
        state,
        State {
            declared: [k, k],
            automatic: auto.to_vec(),
            pending,
            closed,
            predecessors: k,
            redirects
        }
    );
    assert_eq!(before, s.snapshot()?);
    eprintln!("{state:?}");
    Ok(())
}
fn join_case(unequal: bool, scoped: bool) -> IrResult<String> {
    let mut s = Session::new()?;
    let entry = s.plain("entry")?;
    let early = s.plain("early")?;
    let late = s.plain("late")?;
    let mid = s.plain("middle")?;
    let via = s.plain("via")?;
    let alt = s.plain("alt")?;
    let join = s.target("join")?;
    let x = s.variable("x")?;
    let z = s.variable("z")?;
    let work = Work { join, x, z };
    observe(&s, join, 0, &[], 0, false, 0)?;
    s.at(entry, |mut b| {
        let test = b.int_add(b.argument(), -1)?;
        b.if_zero(test, early, late)
    })?;
    s.seal(early)?;
    s.seal(late)?;
    s.at(early, |mut b| {
        b.assign(x, b.argument())?;
        b.br(mid)
    })?;
    let m = s.at(mid, |mut b| {
        let v = b.use_var(x)?;
        let saved = b.retain(v)?;
        let test = b.int_add(b.argument(), -2)?;
        b.if_zero(test, alt, via)?;
        Ok(saved)
    })?;
    s.seal(via)?;
    s.seal(alt)?;
    {
        open!(b = s, via);
        let mut b = b;
        let n = b.argument();
        let inherited = b.resolve(m)?;
        let fee = charge(&mut b, n, 10)?;
        let cost = b.int_add(fee, 2)?;
        b.assign(z, cost)?;
        let edge = join.call((inherited, fee));
        b.switch(n, edge, &[(1, edge), (3, edge)])?;
    }
    observe(&s, join, 3, &[], 0, false, 0)?;
    let saved = if scoped {
        s.at(join, |b| start_join(b, work))?
    } else {
        open!(b = s, join);
        start_join(b, work)?
    };
    observe(&s, join, 3, &[0, 0], 2, false, 0)?;
    s.at(alt, |mut b| {
        let n = b.argument();
        let fee = b.int_add(n, 20)?;
        let cost = b.int_add(fee, 3)?;
        b.assign(z, cost)?;
        b.assign(x, n)?;
        b.br_call(join.call((n, fee)))
    })?;
    observe(&s, join, 4, &[0, 0], 2, false, 0)?;
    s.seal(join)?;
    observe(&s, join, 4, &[4, 4], 0, true, 0)?;
    s.at(late, |mut b| {
        let n = b.argument();
        let value = if unequal { b.int_add(n, 1)? } else { n };
        b.assign(x, value)?;
        b.br(mid)
    })?;
    s.seal(mid)?;
    if unequal {
        observe(&s, join, 4, &[4, 4], 0, true, 0)?;
    } else {
        observe(&s, join, 4, &[4], 0, true, 2)?;
    }
    assert_eq!(s.retired(m)?, !unequal);
    assert_eq!(s.retired(saved.x)?, !unequal);
    for v in [saved.z, saved.pre, saved.first] {
        assert!(!s.retired(v)?);
    }
    let mut moved = s;
    moved.at(join, |mut b| {
        let (a, fee) = b.params(join)?;
        let pre = b.resolve(saved.pre)?;
        let first = b.resolve(saved.first)?;
        let old = b.resolve(saved.x)?;
        let cost = b.resolve(saved.z)?;
        b.assign(x, fee)?;
        let weighted = b.mul(a, 2)?;
        let mut total = b.int_add(weighted, first)?;
        for addend in [pre, old, cost] {
            total = b.int_add(total, addend)?;
        }
        b.ret(total)
    })?;
    moved.verified()
}

fn main() -> IrResult<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let ir = join_case(args[0] == "unequal", args[1] == "scoped")?;
    println!("{ir}");
    Ok(())
}
