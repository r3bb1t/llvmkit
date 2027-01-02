//! An ordinary pass over a checked editor and a reusable rewrite helper.
#![forbid(unsafe_code)]
use transformlab::*;
pub fn constants_first(editor: &mut Editor<'_>) {
    while let Some(binary) = editor.next_binary() {
        let (lhs, rhs) = binary.operands();
        match (binary.kind(), lhs.constant(), rhs.constant()) {
            (BinaryKind::Add, None, Some(_)) => binary.set_operands(rhs, lhs),
            _ => (),
        }
    }
}
pub fn identities(editor: &mut Editor<'_>) {
    while let Some(i) = editor.next_binary() {
        identity(i)
    }
}
fn identity(i: BinaryEdit<'_, '_>) {
    let (a, b) = i.operands();
    match i.kind() {
        BinaryKind::Add if a.is_zero() => i.replace_with(b),
        BinaryKind::Sub | BinaryKind::Add if b.is_zero() => i.replace_with(a),
        _ => (),
    }
}
#[cfg(feature = "oracle")]
fn main() -> Result<()> {
    let mut m = Module::fixture(Shape::Mixed, 16)?.verify()?;
    println!("{}", oracle::emit(&m).0);
    for pass in [constants_first, identities] {
        m.run(|e| {
            e.analyze()?;
            let n = e.analyze_count();
            pass(e);
            e.analyze()?;
            assert_eq!(n, e.analyze_count());
            Ok(())
        })?;
        m.audit()?;
        println!("; ---after---\n{}", oracle::emit(&m).0);
    }
    let mut h = Module::fixture(Shape::Cold, 2)?.verify()?;
    h.run(|e| {
        e.analyze()?;
        let i = e.next_binary().unwrap();
        let (x, _) = i.operands();
        i.set_operands(x, x);
        e.analyze()?;
        assert_eq!(2, e.analyze_count());
        e.rewind();
        assert!(e.next_add().unwrap().depends_on_first()?);
        Ok(())
    })?;
    h.audit()
}
#[cfg(not(feature = "oracle"))]
fn main() -> Result<()> {
    let mut m = Module::fixture(Shape::Mixed, 4)?.verify()?;
    m.run(|e| {
        constants_first(e);
        e.rewind();
        identities(e);
        Ok(())
    })?;
    m.audit()
}
