// Private nested module can inspect both row encodings. Exercise all
// registered links and cold payloads. Scope is between visits with default folding.
fn id64(v: super::Id) -> Id {
    Id {
        function: v.function,
        slot: v.slot as usize,
        serial: v.serial as usize,
    }
}
fn copy_wide(g: &super::Body, fail_after: Option<usize>) -> Result<Body> {
    if g.pending {
        return Err(Interrupted);
    }
    if g.folder.is_some() {
        return Err(Unavailable);
    }
    let mut w = Body {
        owner: g.owner,
        width: g.width,
        tail: g.tail as usize,
        stamp: g.stamp,
        observed: g.observed,
        done: g.done,
        ..Body::default()
    };
    w.pool.serial = g.pool.serial as usize;
    for i in 0..g.pool.len() {
        if fail_after == Some(i) {
            return Err(Storage);
        }
        let r = g.pool.read(i as u32).map_err(|_| Corrupt)?;
        use super::Code as C;
        let op = match r.op {
            C::Arg => Code::Arg,
            C::Gone => Code::Gone,
            C::Const => Code::Const,
            C::Ret => Code::Ret,
            C::Slot => Code::Slot,
            C::Field => Code::Field,
            C::Store => Code::Store,
            C::Load => Code::Load,
            C::Call => Code::Call,
            C::More => Code::More,
            C::Add => Code::Add,
        };
        let inputs = r.inputs.map(|e| Edge {
            def: e.def as usize,
            prev: e.prev as usize,
            next: e.next as usize,
        });
        w.pool.data.prepare()?;
        w.pool.data.append(Row {
            op,
            head: r.head as usize,
            serial: r.serial as usize,
            inputs,
            width: r.width,
            links: r.links.map(|l| l as usize),
        })?;
    }
    w.pool
        .free
        .try_reserve(g.pool.free.len())
        .map_err(|_| Storage)?;
    w.pool.free.extend(g.pool.free.iter().map(|k| *k as usize));
    w.constants
        .dense
        .try_reserve(g.constants.dense.len())
        .map_err(|_| Storage)?;
    w.constants
        .dense
        .extend(g.constants.dense.iter().map(|k| *k as usize));
    w.constants
        .sparse
        .try_reserve(g.constants.sparse.len())
        .map_err(|_| Storage)?;
    for (k, v) in &g.constants.sparse {
        w.constants.sparse.insert(*k, *v as usize);
    }
    if let Some(c) = &g.cold {
        let mut d = Box::<Cold>::default();
        d.notes.try_reserve(c.notes.len()).map_err(|_| Storage)?;
        d.vars.try_reserve(c.vars.len()).map_err(|_| Storage)?;
        for (k, v) in &c.notes {
            d.notes.insert(*k as usize, v.clone());
        }
        for (k, v) in &c.vars {
            d.vars.insert(*k, id64(*v));
        }
        w.cold = Some(d)
    }
    Ok(w)
}
#[test]
fn transition() {
    for size in [4usize, 4096, 100000] {
        let mut g = super::Body::new(64).unwrap();
        let x = g.id(0).unwrap();
        let y = g.id(1).unwrap();
        let live = g
            .visit(|mut b| {
                let x = b.resolve(x)?;
                let mut v = b.resolve(y)?;
                let p = b.slot()?;
                let f = b.field(p)?;
                b.store(v, f)?;
                v = b.load(f)?;
                let z = b.literal(-17)?;
                v = b.call3(v, x, z)?;
                for _ in 0..size {
                    v = b.add(x, v)?;
                }
                b.record(v, "value".to_owned(), 4)?;
                b.assign(12, v)?;
                b.keep(v)
            })
            .unwrap();
        let dead = g
            .visit(|mut b| {
                let v = b.resolve(x)?;
                let z = b.add(v, v)?;
                b.keep(z)
            })
            .unwrap();
        let t = g.snapshot().unwrap();
        g.change(t, dead, None).unwrap();
        let t = g.snapshot().unwrap();
        assert!(matches!(copy_wide(&g, Some(3)), Err(Storage)));
        let old = super::inspect(&g, true).unwrap();
        let start = std::time::Instant::now();
        let mut w = copy_wide(&g, None).unwrap();
        drop(g);
        println!("migrate {size} {} ns", start.elapsed().as_nanos());
        assert_eq!(inspect(&w, true).unwrap(), old);
        assert!(matches!(w.view(id64(dead)), Err(Dead)));
        assert_eq!(w.snapshot().unwrap(), t);
        assert_eq!(w.cold.as_ref().unwrap().vars[&12], id64(live));
        w.visit(|mut b| {
            let z = b.resolve(id64(live))?;
            let k = b.literal(-17)?;
            let r = b.add(z, k)?;
            b.ret(r)
        })
        .unwrap();
        assert!(matches!(w.view(id64(dead)), Err(Dead)));
        inspect(&w, true).unwrap();
    }
}
