//! Shape, folding and helper probes from outside the library.
#![forbid(unsafe_code)]
use emission::*;

fn twice<'f, C>(block: &mut Block<'f, C>, v: Int<'f>) -> Int<'f> {
    block.int_mul(v, 2i64)
}
fn choose<'f, C, T: Integer>(
    block: &mut Block<'f, C>,
    x: Value<'f, T>,
    y: Value<'f, T>,
) -> Value<'f, T> {
    let c = block.icmp(IntPredicate::Slt, x, y);
    block.select(c, x, y)
}
fn arithmetic<C>(mut entry: Block<'_, C>) -> C {
    let (x, y, cond) = entry.params();
    let a = entry.int_add(x, y);
    let b = twice(&mut entry, a);
    let c = entry.with(|w| w.int_add(a, b));

    let wide = entry.zext::<Width<137>>(c);
    let total = entry.int_add(wide, wide);
    let narrow = entry.trunc::<i64>(total);
    let score = entry.sitofp::<f64>(narrow);
    let negative = entry.fneg(score);
    let offset = entry.fp_add(negative, 0.25f64);
    let test = entry.fcmp(FloatPredicate::Olt, score, offset);
    let selected = entry.select(test, narrow, c);

    let seed = entry.poison::<Vector<i64, Len<4>>>();
    let fixed = entry.insert_element(seed, x, 0);
    let splat = entry.shuffle_zero(fixed, fixed, Len::<2>);
    let lane = entry.extract_element(splat, 1);
    let result = choose(&mut entry, selected, lane);

    let initial = entry.poison::<Vector<i64, ScalableLen<4>>>();
    let vector = entry.insert_element(initial, y, 0);
    let broadcast = entry.shuffle_zero(vector, vector, ScalableLen::<4>);
    let added = entry.int_add(broadcast, broadcast);
    let smaller = choose(&mut entry, added, broadcast);
    let first = entry.extract_element(smaller, 0);

    let report = entry.int_add_with(40i64, 2i64, AddOptions::default().named("unused"));
    let Emission::Reused(answer) = report else {
        panic!("fixture requires folding")
    };
    assert_eq!(answer.as_constant_int(), Some(42));
    let named = entry.int_add_named(result, answer, "sum");
    let added = entry.int_add_with(first, named, AddOptions::default().nsw());
    let Emission::Inserted(add) = added else {
        panic!("fixture requires insertion")
    };
    let output = entry.select(cond, add.result(), named);
    entry.ret(output)
}
fn literals<C>(mut e: Block<'_, C>) -> C {
    let x = e.params().0;
    let rhs = e.int_add(x, 4);
    let lhs = e.int_add(4, x);
    let predicted: Int<'_> = e.int_add(4, 5);
    let defaulted = e.int_add(4, 5);
    let result = e.int_add(lhs, rhs);
    let _ = (predicted, defaulted);
    e.ret(result)
}
fn main() {
    let mut fixture = Storage::default();
    make_guard!(literal);
    let literal_ir = literals(
        fixture
            .module()
            .unwrap()
            .add_function(Declaration(0), literal)
            .append_block(),
    )
    .ir();
    assert!(literal_ir.contains("add i32 4, 5"));
    assert!(literal_ir.contains("add i64 4, %x") && literal_ir.contains("add i64 %x, 4"));
    println!("; case literals\n{literal_ir}");
    let mut one = Storage::default();
    make_guard!(id);
    let f = one.module().unwrap().add_function(Declaration(0), id);
    let text = arithmetic(f.append_block()).ir();
    let mut two = Storage::default();
    let scoped = two
        .module()
        .unwrap()
        .define(Declaration(0), |f| arithmetic(f.append_block()));
    assert_eq!(text, scoped.ir());
    for part in [
        "zext i64",
        "add i137",
        "add nsw i64",
        "<vscale x 4 x i1>",
        "<2 x i64>",
        ", 42",
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert!(!text.contains("add i64 40, 2"));
    println!("; case arithmetic\n{text}");
}
