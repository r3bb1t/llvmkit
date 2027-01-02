//! Timed consumer. Arithmetic and assertion infrastructure stays out of graph.rs.
#![forbid(unsafe_code)]
#![allow(dead_code)]
use transformlab::{oracle::*, *};
#[path = "client.rs"]
mod client;
#[path = "opclient.rs"]
mod opclient;
#[path = "../performance-lab/src/timer.rs"]
mod timer;
use std::hint::black_box;
use timer::{Trace, serve, tick};
#[cfg(alloc_stats)]
#[global_allocator]
static ALLOC: &stats_alloc::StatsAlloc<std::alloc::System> = &stats_alloc::INSTRUMENTED_SYSTEM;
#[cfg(alloc_stats)]
fn stamp() -> stats_alloc::Stats {
    ALLOC.stats()
}
#[cfg(not(alloc_stats))]
fn stamp() {}
fn drive(key: &str, n: usize, r: usize, out: Option<&str>) -> Trace {
    let (mode, shape) = key.split_once('_').unwrap();
    let s = match shape {
        "many" => Shape::Many,
        "chain" => Shape::Chain,
        "mixed" => Shape::Mixed,
        "fan" => Shape::Fan,
        "calls" => Shape::Calls,
        "join" => Shape::Join,
        "flow" => Shape::Flow,
        "cold" => Shape::Cold,
        _ => panic!("input"),
    };
    let a0 = stamp();
    let t0 = tick();
    let unverified = Module::fixture(s, n).unwrap();
    let t1 = tick();
    let a1 = stamp();
    let mut m = unverified.verify().unwrap();
    let t2 = tick();
    if let Some(path) = out {
        std::fs::write(format!("{path}.before"), emit(&m).0).unwrap();
    }
    let mut list = Vec::new();
    let a2 = stamp();
    let t3 = tick();
    let mut last = 0;
    for _ in 0..r {
        m.run(|e| {
            if mode == "batch" {
                black_box(e.analyze()?);
            }
            match mode {
                "work" => {
                    client::collect(e, &mut list)?;
                    client::process_worklist(e, &mut list)?;
                }
                "binary" => opclient::identities(e),
                "role" => {
                    while let Some(add) = e.next_add() {
                        let (_, rhs) = add.operands();
                        if rhs.is_zero() {
                            add.replace_with_left()
                        }
                    }
                }
                "split" => {
                    client::simplify(e);
                    e.rewind();
                    client::combine(e)?;
                }
                "dynamic" => {
                    let f: fn(&mut Editor<'_>) -> Result<()> = black_box(client::combine);
                    f(e)?;
                }
                _ if s == Shape::Flow => client::analyze(e)?,
                _ => client::combine(e)?,
            }
            client::sweep(e);
            if s == Shape::Flow || mode == "batch" {
                last = black_box(e.analyze()?);
            }
            Ok(())
        })
        .unwrap();
        if mode == "audit" {
            m.audit().unwrap();
        }
    }
    let t4 = tick();
    let a3 = stamp();
    m.audit().unwrap();
    if s == Shape::Flow || mode == "batch" {
        assert_eq!(last, result(&m));
    }
    let t5 = tick();
    let (text, count) = emit(&m);
    if let Some(path) = out {
        std::fs::write(path, &text).unwrap();
        eprintln!("layout {:?} usage {:?}", sizes(), usage(&m));
    }
    let bytes = black_box(text.len());
    let t6 = tick();
    drop((m, text, list));
    let t7 = tick();
    let a4 = stamp();
    #[cfg(alloc_stats)]
    for (stage, delta) in [
        ("build", a1 - a0),
        ("initial", a2 - a1),
        ("edit", a3 - a2),
        ("end", a4 - a3),
    ] {
        eprintln!(
            "{key} {n} {r} {stage} {} {} {} {} {} {}",
            delta.allocations,
            delta.deallocations,
            delta.reallocations,
            delta.bytes_allocated,
            delta.bytes_deallocated,
            delta.bytes_reallocated
        );
    }
    let _ = (a0, a1, a2, a3, a4);
    Trace {
        count,
        uses: last,
        bytes,
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
    }
}
fn main() {
    serve(|s, n, r, _, o| drive(s, n, r, o))
}
