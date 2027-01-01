//! A fallible operation after an already committed prefix.
#![forbid(unsafe_code)]
use refine::*;
type Pair = fn(i64, i64) -> i64;
type Function<'s> = FunctionBuilder<'s, Pair>;
fn ordinary<'s>(
    f: Function<'s>,
    cx: &mut Context<impl Sized>,
    bits: u32,
) -> Result<ModuleBuilder<'s>, WidthError> {
    let mut b = f.entry(cx);
    let (x, y) = b.params();
    let sum = b.int_add(x, y);
    let a = b.zext_to(sum, bits)?;
    let other = b.zext_to(y, bits)?;
    let (mut e, l, r) = b.match_width(a, other)?;
    let v = e.int_add(l, r);
    let result = e.low_word(v);
    Ok(b.ret(result))
}
fn scoped(f: Function<'_>, bits: u32) -> Result<ModuleBuilder<'_>, WidthError> {
    f.try_with_entry(|mut b| {
        let (x, y) = b.params();
        let sum = b.int_add(x, y);
        let a = b.zext_to(sum, bits)?;
        let other = b.zext_to(y, bits)?;
        let (mut e, l, r) = b.match_width(a, other)?;
        let v = e.int_add(l, r);
        let result = e.low_word(v);
        Ok(b.ret(result))
    })
}

fn main() {
    let mut cx = Context::try_current().unwrap();
    for (bits, case) in [(129, "success"), (17, "recover")] {
        let mut expected = None;
        for direct in [true, false] {
            let mut storage = Storage::default();
            let f = storage
                .module()
                .unwrap()
                .add_function::<Pair>("partial")
                .unwrap();
            let outcome = if direct {
                ordinary(f, &mut cx, bits)
            } else {
                scoped(f, bits)
            };
            let m = match outcome {
                Ok(m) => {
                    assert_eq!(bits, 129);
                    m
                }
                Err(WidthError::InvalidExtension(17)) => {
                    assert!(matches!(storage.module(), Err(Error::Incomplete)));
                    assert!(matches!(
                        storage.resume::<fn(f64) -> f64>(),
                        Err(Error::WrongSignature)
                    ));
                    let f = storage.resume::<Pair>().unwrap();
                    let mut b = f.entry(&mut cx);
                    let (x, y) = b.params();
                    // The application chooses what to emit after the failed attempt.
                    let replacement = b.int_mul(x, y);
                    b.ret(replacement)
                }
                Err(e) => panic!("unexpected test result {e:?}"),
            };
            let text = m.ir();
            assert_eq!(text.matches(" = add i64 ").count(), 1);
            if bits == 17 {
                assert!(!text.contains("zext"));
                assert!(text.contains("%v1 = mul i64"));
            }
            assert!(matches!(storage.resume::<Pair>(), Err(Error::NoOpenBody)));
            if let Some(prior) = &expected {
                assert_eq!(prior, &text);
                println!("; case {case}\n{text}");
            }
            expected = Some(text);
        }
    }
}
