#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;
fn main() -> Result<(), Error> {
    let mut owned = Module::new();
    let mut f = owned.add_function::<Pair>("sum")?;
    let prior = f.visit(|b| {
        let (x, y) = b.params();
        let a = b.int_add(x, y);
        b.id(a)
    });
    // No root setup, no new function, no explicit suspend.
    let current = f
        .visit(|b| {
            let a = b.admit(&prior)?;
            let v = b.int_mul(a, 4i64);
            Ok::<_, Admission>(b.id(v))
        })
        .unwrap();
    f.try_with_entry(|b| {
        let result = b.admit(&current)?;
        Ok::<_, Admission>(b.ret(result))
    })
    .unwrap();
    println!("; case borrowed-visits\n{}", owned.ir()?);

    let f = OwnedFunction::<Pair>::new("sum")?;
    let Err((Admission::ForeignOwner, mut interrupted)) = f.try_with_entry(|mut b| {
        let (x, y) = b.params();
        b.int_add(x, y);
        let wrong = b.admit(&current)?;
        Ok::<_, Admission>(b.ret(wrong))
    }) else {
        panic!("wrong id outcome")
    };
    assert!(matches!(interrupted.ir(), Err(Error::Incomplete)));
    interrupted.resume::<Pair>()?.with_entry(|b| {
        let (x, _) = b.params();
        b.ret(x)
    });
    let text = interrupted.ir()?;
    assert!(text.contains(" = add "));
    println!("; case owner-preserved\n{text}");

    let f = OwnedFunction::<Pair>::new("already_done")?;
    let Err(("late", mut done)) = f.try_with_entry(|b| {
        let (x, _) = b.params();
        b.ret(x);
        Err("late")
    }) else {
        panic!("callback outcome")
    };
    assert!(matches!(done.resume::<Pair>(), Err(Error::NoOpenBody)));
    println!("; case after-ret\n{}", done.ir()?);
    Ok(())
}
