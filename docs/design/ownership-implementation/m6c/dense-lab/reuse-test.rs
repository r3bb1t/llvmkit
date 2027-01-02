#[test]
fn recycled_before_older_live_row() -> Result<()> {
    let mut g = Body::new(64)?;
    let x = g.id(0)?;
    let add = |g: &mut Body, y: Id| {
        g.visit(|mut w| {
            let a = w.resolve(x)?;
            let b = w.resolve(y)?;
            let c = w.add(a, b)?;
            w.keep(c)
        })
    };
    let one = add(&mut g, x)?;
    let two = add(&mut g, x)?;
    let t = g.snapshot()?;
    g.change(t, one, None)?;
    let three = add(&mut g, two)?;
    assert_eq!(one.slot, three.slot);
    assert_ne!(one.serial, three.serial);
    assert!(matches!(g.view(one), Err(Dead)));
    let t = g.snapshot()?;
    assert_eq!(g.change(t, two, Some(three)), Err(Unavailable));
    g.visit(|w| {
        let y = w.resolve(three)?;
        w.ret(y)
    })?;
    assert_eq!(inspect(&g, true)?, (3, 5));
    let mut text = String::new();
    render(&g, 0, &mut text)?;
    assert!(text.contains("%3 = add i64 %0, %2"));
    Ok(())
}
