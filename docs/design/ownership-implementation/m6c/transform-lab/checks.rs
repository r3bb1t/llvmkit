//! Adversarial external control driver. LLVM has no authority, forgetting or ABA tests.
#![forbid(unsafe_code)]
#![allow(dead_code)]
#[path = "client.rs"]
mod client;
use std::panic::{AssertUnwindSafe, catch_unwind};
use transformlab::*;
fn tested() -> Result<()> {
    let mut m = Module::fixture(Shape::Chain, 40)?.verify()?;
    let mut ids = Vec::new();
    m.run(|e| {
        client::collect(e, &mut ids)?;
        Ok(())
    })?;
    assert_eq!(ids.len(), 40);
    let expired = ids[0];
    let last = ids[39];
    let mut foreign = Module::fixture(Shape::Chain, 40)?.verify()?;
    assert_eq!(foreign.live(last), Err(Error::Owner));
    foreign.run(|e| {
        assert_eq!(
            e.next_add().unwrap().replace_with_id(last),
            Err(Error::Owner)
        );
        Ok(())
    })?;
    m.run(|e| {
        assert_eq!(e.analyze()?, 122);
        assert_eq!(
            e.next_add().unwrap().replace_with_id(last),
            Err(Error::Unavailable)
        );
        e.rewind();
        let seen = e.next_add().unwrap();
        std::mem::forget(seen);
        assert_eq!(e.analyze_count(), 1);
        e.rewind();
        let i = e.next_add().unwrap();
        let (x, _) = i.operands();
        i.replace_with(x);
        assert!(matches!(e.revisit_add(expired), Err(Error::Dead)));
        assert_eq!(e.analyze()?, 121);
        assert_eq!(e.analyze_count(), 1);
        Ok(())
    })?;
    assert_eq!(m.live(expired), Err(Error::Dead));
    m.audit()?;
    let mut new = None;
    m.run(|e| {
        let a = e.next_add().unwrap();
        let target = a.id();
        let copy = a.insert_copy()?;
        new = Some(copy);
        e.revisit_add(target)?.replace_with_id(copy)?;
        assert_eq!(e.analyze()?, 121);
        assert_eq!(e.analyze_count(), 2);
        Ok(())
    })?;
    let new = new.unwrap();
    oracle::reused(expired, new);
    m.live(new)?;
    assert_eq!(m.live(expired), Err(Error::Dead));
    m.audit()?;
    let declined = m.run(|e| {
        let i = e.next_add().unwrap();
        let (x, _) = i.operands();
        i.replace_with(x);
        Err(Error::Unavailable)
    });
    assert_eq!(declined, Err(Error::Unavailable));
    assert_eq!(m.live(new), Err(Error::Dead));
    m.audit()?;
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            let _ = m.run(|e| {
                client::simplify(e);
                panic!("external abort after coherent prefix")
            });
        }))
        .is_err()
    );
    m.audit()?;
    m.run(|e| {
        e.dead_code();
        e.analyze()?;
        Ok(())
    })?;
    m.audit()?;
    println!(
        "foreign, unavailable, forgotten, free-list ABA, checked insertion and callback prefix passed"
    );
    for kind in [
        Shape::Many,
        Shape::Join,
        Shape::Calls,
        Shape::Fan,
        Shape::Mixed,
        Shape::Flow,
        Shape::Cold,
    ] {
        let mut r = Module::fixture(kind, 97)?.verify()?;
        r.run(|e| {
            e.analyze()?;
            Ok(())
        })?;
        r.audit()?;
        client::rewrite_identities(&mut r)?;
        r.audit()?;
        for _ in 0..5 {
            r.run(|e| {
                client::pipeline(e)?;
                e.analyze()?;
                Ok(())
            })?;
            r.audit()?;
        }
    }
    oracle::ordering()?;
    oracle::negative()?;
    println!("mixed worklists, 35 repeats, multiplicity, use order and corruption controls passed");
    // Linear teardown and cursor operation across deep graphs.
    let mut r = Module::fixture(Shape::Chain, 100_000)?.verify()?;
    r.run(client::pipeline)?;
    r.audit()?;
    println!("100000-step chain passed");
    Ok(())
}
#[cfg(not(testfault))]
fn main() -> Result<()> {
    tested()
}
#[cfg(testfault)]
fn main() -> Result<()> {
    let mut m = Module::fixture(Shape::Chain, 37)?.verify()?;
    let mut ids = Vec::new();
    m.run(|e| {
        client::collect(e, &mut ids)?;
        e.analyze()?;
        Ok(())
    })?;
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            let _ = m.run(client::pipeline);
        }))
        .is_err()
    );
    assert_eq!(m.audit(), Err(Error::Interrupted));
    assert_eq!(m.live(ids[0]), Err(Error::Interrupted));
    assert_eq!(m.run(client::pipeline), Err(Error::Interrupted));
    println!("injected interior fault rejected read, verification, edit and cached use");
    Ok(())
}
