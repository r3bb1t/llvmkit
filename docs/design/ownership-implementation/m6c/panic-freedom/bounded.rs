//! Exhaustive over the chosen alphabet and depth. Independent of writer internals.
use super::audit;
use closed::{Body, Source};

pub fn run() {
    let mut count = 0;
    for depth in 0..=4 {
        for program in 0..10u32.pow(depth) {
            for close in [false, true] {
                let mut body = Body::default();
                let mut rows = Vec::new();
                let mut path = program;
                let result = body
                    .visit(|mut b| {
                        let x = b.argument();
                        let mut v = x;
                        for _ in 0..depth {
                            let (a, d) = match path % 10 {
                                0 => (x, v),
                                1 => (v, v),
                                2 => (v, b.literal(0)),
                                3 => (v, b.literal(i32::MAX)),
                                4 => (b.literal(-1), v),
                                5 => (v, b.literal(1)),
                                6 => (b.literal(i32::MAX), b.literal(1)),
                                7 => (b.literal(0), b.literal(1)),
                                8 => (x, x),
                                _ => (x, b.literal(0)),
                            };
                            path /= 10;
                            let old = b.latest();
                            v = b.int_add(a, d);
                            let expected = match (a.source(), d.source()) {
                                (Source::Bits(l), Source::Bits(r)) => {
                                    // Truncate the full precision signed sum to the low word.
                                    let sum = i64::from(l) + i64::from(r);
                                    Some(Source::Bits(sum as i32))
                                }
                                (other, Source::Bits(0)) => Some(other),
                                _ => None,
                            };
                            if let Some(s) = expected {
                                assert_eq!(v.source(), s);
                                assert_eq!(b.latest(), old);
                            } else {
                                let line = b.latest().unwrap();
                                assert_ne!(old, Some(line));
                                assert_eq!(v.source(), Source::Add(line));
                                rows.push((line, [a.source(), d.source()]));
                            }
                        }
                        let src = v.source();
                        if close {
                            b.ret(v);
                        }
                        src
                    })
                    .unwrap();
                assert_eq!(body.returned().map(|(s, _)| s), close.then_some(result));
                let mut actual = Vec::new();
                body.inspect(|id, args, _| actual.push((id, args)), |_, _| {});
                assert_eq!(rows, actual);
                assert_eq!(audit(&mut body), audit(&mut body));
                closed::release(body);
                count += 1;
            }
        }
    }
    assert_eq!(count, 22_222);
    eprintln!("{count} bounded construction histories");
}
