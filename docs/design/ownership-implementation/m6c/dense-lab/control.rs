#[test]
fn generation_and_reclaim() -> Result<()> {
    let mut a = Body::new(37)?;
    let b = Body::new(37)?;
    assert_eq!(a.visit(|v| v.resolve(b.id(0)).map(|_| ())), Err(Owner));
    let x = a.id(0);
    let add = |g: &mut Body| {
        g.visit(|mut w| {
            let v = w.resolve(x)?;
            let p = w.add(v, v)?;
            Ok(w.keep(p))
        })
    };
    let p = add(&mut a)?;
    assert_eq!(a.uses(0)?, 2);
    let t = a.snapshot()?;
    assert_eq!(inspect(&a, true)?, (1, 2));
    assert_eq!(a.snapshot()?, t);
    let q = add(&mut a)?;
    assert_eq!(a.change(t, p, None), Err(Stale));
    let t = a.snapshot()?;
    assert_eq!(a.change(t, p, Some(q)), Err(Unavailable));
    a.change(t, q, Some(p))?;
    let t = a.snapshot()?;
    assert_eq!(a.change(t, p, None), Err(InUse));
    a.change(t, q, None)?;
    let o = a.pool.data.len();
    let r = add(&mut a)?;
    assert_ne!(r, q);
    assert!(matches!(a.view(q), Err(Dead)));
    #[cfg(directory)]
    assert_eq!(o, a.pool.data.len());
    inspect(&a, true)?;
    a.visit(|mut w| {
        let a = w.literal((1 << 37) - 1)?;
        let b = w.literal(1)?;
        let r = w.add(a, b)?;
        assert_eq!(r.c, Some(0));
        w.ret(r)
    })?;
    assert_eq!(a.visit(|_| Ok(())), Err(Closed));
    inspect(&a, true)?;
    Ok(())
}
#[test]
fn pending_and_callback() -> Result<()> {
    let mut g = Body::new(64)?;
    let x = g.id(0);
    let run = |g: &mut Body| {
        g.visit(|mut b| {
            let x = b.resolve(x)?;
            let r = b.add(x, x)?;
            std::mem::forget(b);
            Ok(r.slot)
        })
    };
    #[cfg(custom)]
    {
        g.folder = Some(|_, _| panic!("injected folder fault"));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut g))).is_err());
        assert_eq!(g.uses(0)?, 0);
        g.folder = None;
    }
    run(&mut g)?;
    assert_eq!(g.uses(0)?, 2);
    g.inject = true;
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut g))).is_err());
    assert_eq!(g.uses(0), Err(Interrupted));
    assert_eq!(run(&mut g), Err(Interrupted));
    Ok(())
}
