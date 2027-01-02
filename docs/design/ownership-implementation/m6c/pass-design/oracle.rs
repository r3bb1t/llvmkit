//! Adversarial oracle only. Test driver assertions, IO and unwinding are outside lib paths.
use super::*;
use std::fmt::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};

fn emit(m: &Verified) -> String {
    m.audit().unwrap();
    let mut s = String::new();
    for (i, g) in m.0.gs.iter().enumerate() {
        writeln!(s, "@g{i} = global i64 {}", g.value).unwrap();
    }
    for (j, f) in m.0.table.iter().enumerate() {
        writeln!(s, "@addr{j} = global ptr blockaddress(@f{}, %out)", f.i).unwrap();
    }
    for f in &m.0.fs {
        let text = |v: Int| match f.op(v).unwrap() {
            Op::Literal(x) => x.to_string(),
            _ => format!("%v{}", v.i),
        };
        writeln!(s, "define i64 @f{}(i64 %v0) {{\nentry:", f.id.i).unwrap();
        for (i, x) in f.nodes.iter().enumerate() {
            let op = match x.op {
                Some(Op::Add(x, y)) => format!("add i64 {}, {}", text(x), text(y)),
                Some(Op::Load(g)) => format!("load i64, ptr @g{}", g.i),
                Some(Op::Call(t, a)) => format!("call i64 @f{}(i64 {})", t.i, text(a)),
                _ => continue,
            };
            writeln!(s, "  %v{i} = {op}").unwrap();
        }
        match f.exit{
            Exit::Open=>panic!("audit admitted open function"),
            Exit::Ret(v)=>writeln!(s,"  ret i64 {}",text(v)).unwrap(),
            Exit::Join(v)=>writeln!(s,"  br i1 true, label %out, label %out\nout:\n  %p = phi i64 [ {0}, %entry ], [ {0}, %entry ]\n  ret i64 %p",text(v)).unwrap()
        }
        s.push_str("}\n");
    }
    s.push_str("define i32 @main() {\n  %r = call i64 @f0(i64 9)\n  %v = trunc i64 %r to i32\n  ret i32 %v\n}\n");
    s
}
#[test]
fn external() {
    for seed in [0, 1, -1, 7, 17, 115, i64::MIN, i64::MAX] {
        consumer::exercise(seed, |m, name| {
            if let Some(dir) = std::env::var_os("ORACLE") {
                let file = std::path::Path::new(&dir).join(format!("{name}_{seed}.ll"));
                std::fs::write(file, emit(m)).unwrap();
            }
        })
        .unwrap();
    }
}
fn one() -> Result<(Verified, Function, Int, Int)> {
    let mut w = Session::new()?;
    let f = w.function()?;
    let mut b = w.resume(f)?;
    let x = b.param();
    let z = b.literal(0)?;
    let a = b.int_add(x, z)?;
    b.ret(a)?;
    Ok((w.verify()?, f, x, a))
}
#[test]
fn interrupted() {
    let (mut m, f, x, a) = one().unwrap();
    let mut query = Query::new(|r, id| r.shape(id));
    assert_eq!(query.get(m.view(), f), Ok(Shape::Straight));
    // Fault inside a private publication after a physical change, before it is coherent.
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            let _: Result<()> = m.0.publish(f, false, |b, _| {
                b.node(x)?.uses.clear();
                panic!("injected");
            });
        }))
        .is_err()
    );
    assert_eq!(query.get(m.view(), f), Err(Interrupted));
    assert_eq!(m.view().left(a), Err(Interrupted));
    assert_eq!(m.audit(), Err(Interrupted));
    assert!(matches!(m.edit(f), Err(Interrupted)));
}
#[test]
fn ordinary_errors_and_external_unwinding() {
    let (mut m, _, _, a) = one().unwrap();
    let e = m.each(|ed| {
        ed.local().simplify()?;
        Err(Error::Unavailable)
    });
    assert_eq!(e, Err(Unavailable));
    assert_eq!(m.view().uses(a), Err(Dead));
    m.audit().unwrap();
    let (mut m, _, _, a) = one().unwrap();
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            let _ = m.each(|ed| {
                ed.local().simplify()?;
                panic!("pass panic")
            });
        }))
        .is_err()
    );
    assert_eq!(m.view().uses(a), Err(Dead));
    m.audit().unwrap();
}
#[test]
fn forgotten_and_forged() {
    let mut w = Session::new().unwrap();
    let f = w.function().unwrap();
    std::mem::forget(w.resume(f).unwrap());
    assert!(matches!(w.edit(f), Err(Incomplete)));
    assert!(matches!(w.verify(), Err(Incomplete)));
    let (mut m, f, x, _) = one().unwrap();
    m.0.fs[f.i].node(x).unwrap().uses.clear();
    assert_eq!(m.audit(), Err(Invariant));
    let (mut m, f, x, a) = one().unwrap();
    m.0.fs[f.i].node(a).unwrap().op = Some(Op::Add(x, a));
    assert_eq!(m.audit(), Err(Unavailable));
}
#[test]
fn check_freshness_inputs() {
    let (mut m, f, x, a) = one().unwrap();
    m.0.clock = u64::MAX;
    let t = m.view().left(a).unwrap();
    assert_eq!(m.edit(f).unwrap().local().simplify(), Err(Storage));
    assert_eq!(m.view().left(a).unwrap(), t);
    assert_eq!(m.view().uses(x).unwrap(), 1);
    m.audit().unwrap();
}
#[test]
fn agreement_of_current_reads() {
    let mut s = Session::new().unwrap();
    let g = s.global(0).unwrap();
    let fs: Vec<_> = (0..35).map(|_| s.function().unwrap()).collect();
    for &f in &fs {
        let mut b = s.resume(f).unwrap();
        let w = b.load(g).unwrap();
        let x = b.int_add(w, b.param()).unwrap();
        b.ret(x).unwrap();
    }
    let mut m = s.verify().unwrap();
    let mut qs: Vec<_> = fs
        .iter()
        .map(|_| {
            Query::new(|r, f| {
                let k = r.first_load(f)?.ok_or(Incomplete)?;
                r.initializer(k)
            })
        })
        .collect();
    for v in -8..=8 {
        m.set_initializer(g, v).unwrap();
        for (&f, q) in fs.iter().zip(&mut qs) {
            assert_eq!(q.get(m.view(), f), Ok(v));
            assert_eq!(q.get(m.view(), f), Ok(v));
        }
        m.audit().unwrap();
    }
    assert!(qs.iter().all(|q| q.computations() == 17));
}

#[test]
fn shared_block_dependency() -> Result<()> {
    let mut w = Session::new()?;
    let a = w.function()?;
    let b = w.function()?;
    for f in [a, b] {
        let mut entry = w.resume(f)?;
        let z = entry.literal(0)?;
        let v = entry.int_add(entry.param(), z)?;
        entry.branch_twice(v)?;
    }
    let mut m = w.verify()?;
    let x = m.export_join(a)?;
    let y = m.export_join(a)?;
    let save = |m: &Verified, name: &str| {
        let s = emit(m);
        if let Some(dir) = std::env::var_os("ORACLE") {
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ll")), s).unwrap();
        }
    };
    save(&m, "pinned");
    let mut edges = Query::new(|r, id| r.shape(id));
    edges.get(m.view(), a)?;
    m.edit(a)?.local().simplify()?;
    m.retarget(x, b)?;
    assert_eq!(m.edit(a)?.simplify_cfg(), Err(AddressTaken));
    assert_eq!(m.edit(b)?.simplify_cfg(), Err(AddressTaken));
    edges.get(m.view(), a)?;
    assert_eq!(edges.computations(), 1);
    save(&m, "split");
    m.retarget(y, b)?;
    m.edit(a)?.simplify_cfg()?;
    assert_eq!(m.retarget(y, a), Err(Role));
    assert_eq!(edges.get(m.view(), a)?, Shape::Straight);
    assert_eq!(edges.computations(), 2);
    m.audit()?;
    save(&m, "moved");
    // Simulate a broken registrar separately. The independent audit must disagree.
    m.0.fs[b.i].pins.pop();
    assert_eq!(m.audit(), Err(Invariant));
    Ok(())
}
