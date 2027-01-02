//! External downstream test driver. Assertions and thread harness are test-only.
#![forbid(unsafe_code)]
use editlab::*;

struct App {
    work: Session,
    first: Function,
    other: Function,
    helper: Function,
    saved: Int,
    shared: Global,
    unrelated: Global,
}
fn survey(q: &mut Reads<'_>, f: Function) -> Result<i64> {
    let callee = q.callee(f)?.ok_or(Error::Incomplete)?;
    let global = q.first_load(callee)?.ok_or(Error::Incomplete)?;
    q.initializer(global)
}
fn shape(q: &mut Reads<'_>, f: Function) -> Result<Shape> {
    q.shape(f)
}
fn whole(q: &mut Reads<'_>, f: Function) -> Result<Shape> {
    q.observe()?.shape(f)
}
fn simplify(e: &mut Editor<'_>) -> Result<()> {
    e.local().simplify()
}
fn straighten(e: &mut Editor<'_>) -> Result<()> {
    e.simplify_cfg()
}
fn dce(e: &mut Editor<'_>) -> Result<()> {
    e.local().dce()
}
fn begin(weight: i64) -> Result<App> {
    let mut work = Session::new()?;
    let shared = work.global(weight)?;
    let unrelated = work.global(42)?;
    let first = work.function()?;
    let other = work.function()?;
    let helper = work.function()?;
    // A symbolic forward call. Whole-program reasoning would be premature here.
    let mut entry = work.resume(first)?;
    let saved = entry.call(helper, entry.param())?;
    assert_eq!(work.view().uses(saved)?, 0);
    assert!(matches!(work.edit(first), Err(Error::Incomplete)));
    work.scoped(other, |mut b| {
        let x = b.param();
        b.int_add(x, x)?;
        b.ret(x)
    })?;
    dce(&mut work.edit(other)?)?;
    work.scoped(helper, |mut b| {
        let w = b.load(shared)?;
        let sum = b.int_add(b.param(), w)?;
        b.ret(sum)
    })?;
    Ok(App {
        work,
        shared,
        unrelated,
        first,
        other,
        helper,
        saved,
    })
}
pub fn exercise(weight: i64, mut observe: impl FnMut(&Verified, &str)) -> Result<()> {
    let app = begin(weight)?;
    let mut edges = Query::new(shape);
    assert_eq!(edges.get(app.work.view(), app.first)?, Shape::Prefix);
    let mut summary = Query::new(survey);
    assert_eq!(summary.get(app.work.view(), app.first)?, weight);
    let (mut module, first, other, helper, shared, unrelated, old, site, dead, x) =
        std::thread::spawn(move || -> Result<_> {
            let App {
                mut work,
                first,
                other,
                helper,
                shared,
                unrelated,
                saved,
            } = app;
            let mut b = work.resume(first)?;
            let x = b.param();
            let a = b.literal(1)?;
            let neg = b.literal(-1)?;
            let zero = b.int_add(a, neg)?;
            let old = b.int_add(saved, zero)?;
            let site = b.int_add(old, old)?;
            let dead = b.int_add(x, x)?;
            b.branch_twice(site)?;
            Ok((
                work.verify()?,
                first,
                other,
                helper,
                shared,
                unrelated,
                old,
                site,
                dead,
                x,
            ))
        })
        .join()
        .unwrap()?;
    let mut fallback = Query::new(whole);
    assert_eq!(module.view().uses(site)?, 2);
    assert_eq!(module.view().uses(old)?, 2);
    assert_eq!(summary.get(module.view(), first)?, weight);
    assert_eq!(edges.get(module.view(), first)?, Shape::RepeatedJoin);
    fallback.get(module.view(), first)?;
    observe(&module, "before");
    let captured = module.view().left(site)?;
    let mut editor = module.edit(first)?;
    assert_eq!(
        editor.local().replace_left(captured, site),
        Err(Error::Unavailable)
    );
    let mut local = editor.local();
    local.replace_left(captured, x)?;
    let current = module.view().left(site)?;
    module.edit(first)?.local().replace_left(current, old)?;
    assert_eq!(
        module.edit(first)?.local().replace_left(captured, x),
        Err(Error::Stale)
    );
    assert_eq!(
        module.edit(other)?.local().replace_left(current, x),
        Err(Error::Foreign)
    );
    let survives = module.view().left(site)?;
    dce(&mut module.edit(first)?)?;
    assert_eq!(module.view().left(site)?, survives);
    assert_eq!(module.view().uses(dead), Err(Error::Dead));
    edges.get(module.view(), first)?;
    assert_eq!(edges.computations(), 2);
    summary.get(module.view(), first)?;
    assert_eq!(summary.computations(), 3);
    module.set_initializer(unrelated, 13)?;
    summary.get(module.view(), first)?;
    fallback.get(module.view(), first)?;
    assert_eq!((summary.computations(), fallback.computations()), (3, 2));
    module.run((simplify, straighten, dce))?;
    assert_eq!(module.view().uses(old), Err(Error::Dead));
    assert_eq!(module.view().uses(site)?, 1);
    assert_eq!(edges.get(module.view(), first)?, Shape::Straight);
    assert_eq!(
        module.edit(first)?.local().replace_left(survives, x),
        Err(Error::Stale)
    );
    module.audit()?;
    observe(&module, "after");
    let mut count = 0;
    let mut observe_pass = |e: &mut Editor<'_>| {
        count += 1;
        let _ = e.view().shape(e.function())?;
        Ok(())
    };
    module.dynamic(&mut [&mut observe_pass, &mut simplify, &mut straighten, &mut dce])?;
    assert_eq!(count, 3);
    assert_eq!(summary.get(module.view(), first)?, weight);
    module.set_initializer(shared, 11)?;
    let known = summary.get(module.view(), first)?;
    assert_eq!((known, summary.computations()), (11, 5));
    assert_eq!(edges.get(module.view(), first)?, Shape::Straight);
    assert_eq!(edges.computations(), 3);
    module.audit()?;
    observe(&module, "changed");
    // Build an independent module from knowledge, never rebind an old IR identity.
    let mut out = Session::new()?;
    let f = out.function()?;
    let mut b = out.resume(f)?;
    assert_eq!(b.int_add(x, b.param()), Err(Error::Foreign));
    let w = b.literal(known)?;
    let v = b.int_add(b.param(), w)?;
    let doubled = b.int_add(v, v)?;
    b.ret(doubled)?;
    let result = out.verify()?;
    assert_eq!(summary.get(result.view(), first), Err(Error::Foreign));
    assert_eq!(result.view().shape(helper), Err(Error::Foreign));
    observe(&result, "rebuilt");
    Ok(())
}
#[allow(dead_code)]
fn main() -> Result<()> {
    exercise(7, |_, _| {})
}
