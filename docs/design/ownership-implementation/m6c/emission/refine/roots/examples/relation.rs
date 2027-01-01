//! Test-only persistence of an immutable relationship across independent roots.
#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;
fn save(m: &mut Module, bits: u32) -> Result<WidthPair, Error> {
    m.scope(|mut root| {
        let mut b = root.add_function::<Pair>("relation")?.entry();
        let (a, c) = b.params();
        let x = b.zext_to(a, bits).unwrap();
        let y = b.zext_to(c, bits).unwrap();
        let other = b.zext_to(c, bits + 1).unwrap();
        assert!(matches!(
            b.retain_pair(x, other),
            Err(WidthError::Mismatch(..))
        ));
        Ok(b.retain_pair(x, y).unwrap())
    })
}
fn main() -> Result<(), Error> {
    let mut m = Module::new();
    let saved = save(&mut m, 137)?;
    assert_eq!(saved.bits(), 137);
    let mut second = Module::new();
    let mut unrelated = second.add_function::<Pair>("relation")?;
    unrelated.visit(|b| assert!(matches!(b.admit_pair(&saved), Err(Admission::ForeignOwner))));
    let mut moved = m;
    let mut f = moved.resume::<Pair>()?;
    let product = f.visit(|b| {
        let (mut e, l, r) = b.admit_pair(&saved).unwrap();
        let mut v = l;
        for _ in 0..3 {
            v = e.int_mul(v, r);
        }
        let word = e.low_word(v);
        b.id(word)
    });
    f.try_with_entry(|mut b| {
        let early = b.admit(&product)?;
        let (mut e, l, r) = b.admit_pair(&saved)?;
        let sum = e.int_add(l, r);
        let word = e.low_word(sum);
        let result = b.int_add(early, word);
        Ok::<_, Admission>(b.ret(result))
    })
    .unwrap();
    moved.add_function::<Pair>("later")?.with_entry(|mut b| {
        assert!(matches!(
            b.admit_pair(&saved),
            Err(Admission::WrongFunction)
        ));
        let value = b.params().0;
        b.ret(value)
    });
    let text = moved.ir()?;
    assert_eq!(text.matches(" = mul i137 ").count(), 3);
    assert!(text.contains(" = add i137 "));
    println!("; case retained-relation\n{text}");
    Ok(())
}
