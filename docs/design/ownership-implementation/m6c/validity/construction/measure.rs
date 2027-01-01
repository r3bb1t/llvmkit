// Driver appended to sum.rs or discover.rs by measure.py.
use std::{hint::black_box, time::Instant};

fn sample(n: usize, f: &mut impl FnMut()) -> f64 {
    let start = Instant::now();
    for _ in 0..n {
        f()
    }
    start.elapsed().as_secs_f64() * 1e9 / n as f64
}
fn compare(label: &str, na: usize, mut a: impl FnMut(), nb: usize, mut b: impl FnMut()) {
    a();
    b();
    let mut x = [0.; 11];
    let mut y = x;
    for i in 0..x.len() {
        if i % 2 == 0 {
            x[i] = sample(na, &mut a);
            y[i] = sample(nb, &mut b);
        } else {
            y[i] = sample(nb, &mut b);
            x[i] = sample(na, &mut a);
        }
    }
    for (k, mut times) in [("A", x), ("B", y)] {
        times.sort_by(f64::total_cmp);
        println!(
            "{label} {k} ns min {:.2} median {:.2} max {:.2}",
            times[0], times[5], times[10]
        );
    }
}

#[cfg(sum)]
fn batch<const SCOPED: bool>(n: usize) -> Archive {
    let mut archive = Archive::new();
    generativity::make_guard!(tag);
    let mut m = ordinary(&mut archive, tag);
    for _ in 0..n {
        if SCOPED {
            m = m.define("f", |f| body(f));
        } else {
            generativity::make_guard!(fresh);
            m = body(m.fresh(fresh).add_function::<i64, (i64, i64)>("f"));
        }
    }
    archive
}
#[cfg(sum)]
fn main() {
    for n in [1, 64, 512] {
        for model in [batch::<false>(n), batch::<true>(n)] {
            assert_eq!(model[0].inspect(), (n, "", 0));
        }
        compare(
            &format!("functions={n}"),
            32768 / n,
            || {
                black_box(batch::<false>(black_box(n)));
            },
            32768 / n,
            || {
                black_box(batch::<true>(black_box(n)));
            },
        );
    }
}

#[cfg(discover)]
fn audit(a: &Append) -> bool {
    if !a.open.is_empty() || !a.switches.is_empty() || !a.requested.is_empty() {
        return false;
    }
    let graph = &a.defs;
    for f in [Func::Even, Func::Odd] {
        if !graph.done.contains_key(&Key(f, None)) {
            return false;
        }
    }
    let mut expected = BTreeMap::new();
    for (&k, b) in &graph.done {
        if k.1.is_some() && !graph.incoming.contains_key(&k) {
            return false;
        }
        let mut record = |dest| {
            expected
                .entry(Key(k.0, Some(dest)))
                .or_insert_with(Vec::new)
                .push(Id(k, b.ops.len()));
        };
        match &b.end {
            End::Ret => (),
            End::Jump(to) => record(*to),
            End::Switch { default, cases } => {
                record(*default);
                for d in cases.values() {
                    record(*d);
                }
            }
        }
    }
    expected.len() == graph.incoming.len()
        && expected.into_iter().all(|(k, mut ids)| {
            let Some(actual) = graph.incoming.get(&k) else {
                return false;
            };
            if !graph.done.contains_key(&k) {
                return false;
            }
            let mut actual = actual.clone();
            for list in [&mut actual, &mut ids] {
                list.sort_unstable_by_key(|id| (id.0, id.1))
            }
            ids == actual
        })
}
#[cfg(discover)]
fn complete(a: &mut Append) -> bool {
    matches!(a.next(false), Next::Complete(_))
}
#[cfg(discover)]
fn main() {
    for n in [2, 16, 128, 1024] {
        let mut a = drive(false, n);
        let mut b = drive(true, n);
        assert!(audit(&a) && audit(&b) && complete(&mut a) && complete(&mut b));
        compare(
            &format!("blocks={}", b.defs.done.len()),
            500_000,
            || {
                black_box(complete(black_box(&mut a)));
            },
            65_536 / usize::from(n),
            || {
                black_box(audit(black_box(&b)));
            },
        );
        // Corrupt only the private incoming index. Terminal state alone misses this.
        a.defs.incoming.first_entry().unwrap().get_mut().pop();
        assert!(complete(&mut a) && !audit(&a));
    }
}
