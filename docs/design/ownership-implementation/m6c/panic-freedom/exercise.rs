//! Downstream oracle. All maps, asserts, catches and printing live outside the writer.
#![forbid(unsafe_code)]
mod bounded;
use closed::{Block, Body, Int, Line, Source, Terminated, Use};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

fn twice<'p>(b: &mut Block<'p>, x: Int<'p>) -> Int<'p> {
    b.int_add(x, x)
}

fn show(names: &BTreeMap<Line, usize>, src: Source) -> String {
    match src {
        Source::Argument => "%argc".into(),
        Source::Bits(n) => n.to_string(),
        Source::Add(id) => format!("%i{}", names[&id]),
    }
}

fn audit(body: &mut Body) -> String {
    let mut names = BTreeMap::new();
    let mut text = String::from("define i32 @main(i32 %argc) {\nentry:\n");
    let mut heads = BTreeMap::new();
    let mut prior = BTreeMap::new();
    let mut expected = BTreeMap::<Source, Vec<Use>>::new();
    let mut push = |s, u, p| {
        expected.entry(s).or_default().push(u);
        assert!(prior.insert(u, p).is_none());
    };
    body.inspect(
        |id, [a, b], [l, r]| {
            let n = names.len();
            text.push_str(&format!(
                "  %i{n} = add i32 {}, {}\n",
                show(&names, a),
                show(&names, b)
            ));
            assert!(names.insert(id, n).is_none());
            push(a, Use::Left(id), l);
            push(b, Use::Right(id), r);
        },
        |s, u| assert!(heads.insert(s, u).is_none()),
    );
    if let Some((s, p)) = body.returned() {
        push(s, Use::Return, p);
        text.push_str(&format!("  ret i32 {}\n}}\n", show(&names, s)));
    }
    assert_eq!(heads.len(), expected.len());
    for (s, uses) in expected {
        let mut next = Some(heads[&s]);
        for u in uses.into_iter().rev() {
            assert_eq!(next, Some(u));
            next = prior.remove(&u).expect("missing operand occurrence");
        }
        assert_eq!(next, None);
    }
    assert!(prior.is_empty());
    text
}

struct Outside;
impl Drop for Outside {
    fn drop(&mut self) {
        resume_unwind(Box::new(2u8));
    }
}

fn interrupted(body: &mut Body, cut: u8) {
    let p = catch_unwind(AssertUnwindSafe(|| {
        body.visit(|mut b| {
            let x = b.argument();
            if cut == 1 {
                b.scoped(|_| resume_unwind(Box::new(1u8)));
            }
            let _after = Outside;
            twice(&mut b, x);
        })
        .unwrap();
    }));
    assert_eq!(p.unwrap_err().downcast_ref::<u8>(), Some(&cut));
}

fn stress() {
    let mut body = Body::default();
    body.visit(|mut b| {
        let x = b.argument();
        let mut v = x;
        for _ in 0..100_000 {
            v = b.int_add(v, x);
        }
        b.ret(v);
    })
    .unwrap();
    let mut n = 0;
    body.inspect(|_, _, _| n += 1, |_, _| {});
    assert_eq!(n, 100_000);
    drop(body);
}

fn main() {
    bounded::run();
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(stress)
        .unwrap()
        .join()
        .unwrap();
    let mut constants = Body::default();
    constants
        .visit(|mut b| {
            let n = b.int_add(b.literal(i32::MAX), b.literal(1));
            assert_eq!(n.source(), Source::Bits(i32::MIN));
            assert_eq!(b.latest(), None);
            b.ret(n);
        })
        .unwrap();
    assert!(audit(&mut constants).contains("ret i32 -2147483648"));

    let mut body = Body::default();
    let before = audit(&mut body);
    interrupted(&mut body, 1);
    assert_eq!(before, audit(&mut body));
    interrupted(&mut body, 2);
    assert_eq!(audit(&mut body).matches("add i32").count(), 1);
    body.visit(|mut b| {
        let x = b.argument();
        let v = b.int_add(b.literal(-1), x);
        assert_eq!(Some(v.source()), b.latest().map(Source::Add));
        std::mem::forget(b);
    })
    .unwrap();
    let prefix = audit(&mut body);
    assert_eq!(prefix.matches("add i32").count(), 2);
    let mut body = std::thread::spawn(move || {
        let mut graph = body;
        graph
            .visit(|mut b| {
                let x = b.argument();
                let previous = b.latest();
                let c = b.int_add(b.literal(40), b.literal(2));
                let x = b.int_add(x, b.literal(0));
                assert_eq!(b.latest(), previous);
                let sum = b.int_add(x, c);
                let d = b.scoped(|e| twice(e, sum));
                b.ret(d);
            })
            .unwrap();
        graph
    })
    .join()
    .unwrap();
    assert_eq!(body.visit(|_| ()), Err(Terminated));
    let ir = audit(&mut body);
    assert!(ir.starts_with(&prefix));
    assert_eq!(audit(&mut body), ir);
    assert_eq!(ir.matches("add i32").count(), 4);
    print!("{ir}");
}
