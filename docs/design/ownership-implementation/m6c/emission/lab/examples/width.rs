//! The operation body knows nothing about the origin of its shape.
#![forbid(unsafe_code)]
use emission::*;

fn combine<'f, C, T: Arithmetic>(
    e: &mut Block<'f, C>,
    x: Value<'f, T>,
    y: Value<'f, T>,
) -> Value<'f, T> {
    let a = e.int_add(x, y);
    e.int_mul(a, x)
}
fn calculate<C>(mut entry: Block<'_, C>, n: u32) -> C {
    let (x, y, _) = entry.params();
    let base = combine(&mut entry, x, y);
    assert!(matches!(
        entry.zext_to(base, 64),
        Err(WidthError::Invalid(64))
    ));
    let a = entry.zext_to(base, n).unwrap();
    let b = entry.zext_to(y, n).unwrap();
    let wrong = entry.zext_to(y, if n == 65 { 66 } else { 65 }).unwrap();
    assert!(matches!(
        entry.with_same_width(a, wrong, |_, _, _| unreachable!()),
        Err(WidthError::Mismatch(..))
    ));
    make_guard!(width);
    let (l, r) = entry.match_width(a, b, width).unwrap();
    let combined = combine(&mut entry, l, r);
    let part = entry.low_word(combined);
    let rest = entry
        .with_same_width(a, b, |w, i, j| {
            let product = combine(w, i, j);
            w.low_word(product)
        })
        .unwrap();
    let result = entry.int_add(part, rest);
    entry.ret(result)
}
struct Pair(Id<Runtime>, Id<Runtime>);
fn save(blocks: &mut Blocks, label: &BlockId, n: u32) -> Pair {
    make_guard!(visit);
    let mut b = blocks.open(label, visit).unwrap();
    let (x, y, _) = b.params();
    let a = b.zext_to(x, n).unwrap();
    let c = b.zext_to(y, n).unwrap();
    Pair(b.id(a), b.id(c))
}
fn main() {
    let bits = std::env::args().nth(1).map_or(137, |s| s.parse().unwrap());
    let mut storage = Storage::default();
    let m = storage
        .module()
        .unwrap()
        .define(Declaration(12), |f| calculate(f.append_block(), bits));
    let ir = m.ir();
    assert_eq!(ir.matches(&format!("mul i{bits} ")).count(), 2);
    assert_eq!(ir.matches("zext i64").count(), 3);
    println!("; case width\n{ir}");
    let mut blocks = Blocks::default();
    let label = blocks.discover();
    let saved = save(&mut blocks, &label, bits);
    make_guard!(later);
    let mut b = blocks.open(&label, later).unwrap();
    let x = b.admit(&saved.0).unwrap();
    let y = b.admit(&saved.1).unwrap();
    let answer = b
        .with_same_width(x, y, |w, l, r| {
            let t = combine(w, l, r);
            w.low_word(t)
        })
        .unwrap();
    assert!(b.ret(answer).ir().contains(&format!("add i{bits} ")));
}
