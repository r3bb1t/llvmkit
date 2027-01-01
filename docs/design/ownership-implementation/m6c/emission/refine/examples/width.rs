#![forbid(unsafe_code)]
use refine::*;

fn sequence<P, T: Integer>(
    ops: &mut impl IntegerOps<P>,
    mut x: Value<P, T>,
    y: Value<P, T>,
    n: usize,
) -> Value<P, T> {
    for _ in 0..n {
        let sum = ops.int_add(x, y);
        x = ops.int_mul(sum, y);
    }
    x
}

fn main() {
    let mut args = std::env::args().skip(1);
    let n = args.next().map_or(3, |s| s.parse::<usize>().unwrap());
    let bits = args.next().map_or(137, |s| s.parse::<u32>().unwrap());
    let mut cx = Context::try_current().unwrap();
    let mut storage = Storage::default();
    let f = storage
        .module()
        .unwrap()
        .add_function::<fn(i64, i64) -> i64>("chain")
        .unwrap();
    let mut entry = f.entry(&mut cx);
    let (x, y) = entry.params();
    let initial = sequence(&mut entry, x, y, n);
    assert!(matches!(
        entry.zext_to(x, 64),
        Err(WidthError::InvalidExtension(64))
    ));
    assert!(entry.zext_to(x, u32::MAX).is_err());
    let wide = entry.zext_to(initial, bits).unwrap();
    let other = entry.zext_to(y, bits).unwrap();
    let third = entry.zext_to(y, if bits == 97 { 99 } else { 97 }).unwrap();
    assert!(matches!(
        entry.match_width(wide, third),
        Err(WidthError::Mismatch(..))
    ));
    let (mut e, left, right) = entry.match_width(wide, other).unwrap();
    let product = sequence(&mut e, left, right, n);
    let result = e.low_word(product);
    let m = entry.ret(result);
    let ir = m.ir();

    let mut second = Storage::default();
    let f = second
        .module()
        .unwrap()
        .add_function::<fn(i64, i64) -> i64>("chain")
        .unwrap();
    let other = f.with_entry(|mut entry| {
        let (x, y) = entry.params();
        let initial = sequence(&mut entry, x, y, n);
        let a = entry.zext_to(initial, bits).unwrap();
        let b = entry.zext_to(y, bits).unwrap();
        let third = entry.zext_to(y, if bits == 97 { 99 } else { 97 }).unwrap();
        assert!(matches!(
            entry.with_same_width(a, third, |_, _, _| unreachable!()),
            Err(WidthError::Mismatch(..))
        ));
        let result = entry
            .with_same_width(a, b, |mut e, x, y| {
                let product = sequence(&mut e, x, y, n);
                e.low_word(product)
            })
            .unwrap();
        entry.ret(result)
    });
    assert_eq!(ir, other.ir());
    assert_eq!(ir.matches(" = zext ").count(), 3);
    for width in [64, bits] {
        for op in ["mul", "add"] {
            assert_eq!(ir.matches(&format!(" = {op} i{width} ")).count(), n);
        }
    }
    println!("; case width-{bits}-{n}\n{ir}");
}
