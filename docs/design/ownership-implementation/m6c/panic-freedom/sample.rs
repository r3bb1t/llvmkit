//! Relative smoke measurement only. Includes creation and teardown.
#![forbid(unsafe_code)]
use std::hint::black_box;
use std::time::Instant;

fn previous(n: usize, repeated: bool) {
    let body = kernel::scope(|mut b| {
        let x = b.argument();
        let mut value = x;
        for _ in 0..n {
            value = b.int_add(value, if repeated { value } else { x });
        }
        b.ret(value)
    });
    drop(black_box(body));
}

fn candidate(n: usize, repeated: bool) {
    let mut body = closed::Body::default();
    body.visit(|mut b| {
        let x = b.argument();
        let mut value = x;
        for _ in 0..n {
            value = b.int_add(value, if repeated { value } else { x });
        }
        b.ret(value);
    })
    .unwrap();
    drop(black_box(body));
}

fn main() {
    for repeat in [true, false] {
        let mut samples = [Vec::new(), Vec::new()];
        for round in 0..12 {
            for j in 0..2 {
                let i = (j + round) % 2;
                let start = Instant::now();
                match i {
                    0 => previous(30000, repeat),
                    _ => candidate(30000, repeat),
                }
                if round > 0 {
                    samples[i].push(start.elapsed().as_micros());
                }
            }
        }
        for (i, mut group) in samples.into_iter().enumerate() {
            group.sort();
            println!(
                "repeat={repeat} strategy={i} median={} us range={}..{}",
                group[5], group[0], group[10]
            );
        }
    }
}
