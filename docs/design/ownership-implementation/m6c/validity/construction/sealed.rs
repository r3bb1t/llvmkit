//! Repeat the raw ID swap from ../imported.rs with immutable, generatively
//! opened storage. Includes a deliberately forgeable negative control.
#![forbid(unsafe_code)]
use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{DynBrand, IntDyn, IntValue, IntValueId, Module, Verified};
use std::marker::PhantomData;
type Id = IntValueId<IntDyn, DynBrand>;
type Ir = Module<DynBrand, Verified>;
struct Member<'s> {
    id: Id,
    exact: PhantomData<fn(&'s ()) -> &'s ()>,
}
type Visit<'v> = dyn for<'s> FnMut(&Member<'s>, &Member<'s>) + 'v;
// Keep the exact argument pair in an immutable closure, with no mutable
// projection. Import is the sole point of type comparison.
fn bind(m: &Ir, i: u32, j: u32) -> Option<impl for<'v> Fn(&'v mut Visit<'v>) + use<>> {
    let f = m.resolve(m.function_dyn("args")?).ok()?;
    let get = |n| IntValue::<IntDyn, _, _>::try_from(f.param(n).ok()?.as_erased()).ok();
    let a = get(i)?;
    let b = get(j)?;
    if a.ty() != b.ty() {
        return None;
    }
    let x = Member {
        id: a.id(),
        exact: PhantomData,
    };
    let y = Member {
        id: b.id(),
        exact: PhantomData,
    };
    Some(move |visit: &mut Visit<'_>| visit(&x, &y))
}
fn choose<'s>(x: &Member<'s>, y: &Member<'s>, first: bool) -> Id {
    if first { x.id } else { y.id }
}
fn parse() -> Ir {
    parse_dynamic("declare void @args(i37,i37,i39,i39,ptr)")
        .unwrap()
        .verify()
        .unwrap()
}
// A narrower alternative. There are no pre-branded members to reassemble.
// The selection belongs to the already admitted operation.
fn selection(m: &Ir, i: u32, j: u32) -> Option<impl Fn(bool) -> Id + use<>> {
    let f = m.resolve(m.function_dyn("args")?).ok()?;
    let get = |n| IntValue::<IntDyn, _, _>::try_from(f.param(n).ok()?.as_erased()).ok();
    let (a, b) = (get(i)?, get(j)?);
    if a.ty() != b.ty() {
        return None;
    }
    let (x, y) = (a.id(), b.id());
    Some(move |first| if first { x } else { y })
}
fn main() {
    let m = parse();
    let second = parse();
    let a = bind(&m, 0, 1).unwrap();
    let b = bind(&m, 2, 3).unwrap();
    let c = bind(&second, 0, 1).unwrap();
    assert!(bind(&m, 0, 2).is_none() && bind(&m, 0, 4).is_none());
    let mut saved = Vec::new();
    for f in [&a, &b, &c] {
        f(&mut |x, y| saved.push(choose(x, y, false)));
    }
    assert_eq!(m.resolve(saved[0]).unwrap().ty().bit_width(), 37);
    assert_eq!(m.resolve(saved[1]).unwrap().ty().bit_width(), 39);
    assert!(m.resolve(saved[2]).is_err());
    #[cfg(raw)]
    a(&mut |x, _| b(&mut |_, y| std::mem::swap(&mut x.id, &mut y.id)));
    #[cfg(mixed)]
    a(&mut |x, _| {
        b(&mut |_, y| {
            let _ = choose(x, y, true);
        })
    });
    #[cfg(owner)]
    a(&mut |x, _| {
        c(&mut |_, y| {
            let _ = choose(x, y, true);
        })
    });
    #[cfg(escape)]
    {
        let mut leak = None;
        a(&mut |x, _| leak = Some(x));
    }
    let groups = [
        selection(&m, 0, 1).unwrap(),
        selection(&m, 2, 3).unwrap(),
        selection(&second, 0, 1).unwrap(),
    ];
    assert!(selection(&m, 0, 3).is_none());
    for (g, &id) in groups.iter().zip(&saved) {
        assert_eq!(g(false), id);
    }
    #[cfg(fabricate)]
    {
        let mut moved = groups;
        moved[0] = |_| saved[1];
    }
    #[cfg(field)]
    {
        let mut moved = groups;
        moved[0].id = saved[1];
    }
    let mut forged = None;
    a(&mut |x, _| {
        b(&mut |_, y| {
            let rebuilt = Member {
                id: y.id,
                exact: PhantomData,
            };
            forged = Some(choose(x, &rebuilt, false));
        })
    });
    assert_eq!(forged, Some(saved[1]));
    println!(
        "Stored pair bytes {}. Raw reconstruction still lies about width.",
        std::mem::size_of_val(&a)
    );
}
