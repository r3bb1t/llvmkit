#![forbid(unsafe_code)]
use context_probe::*;

enum Lift {}
enum Rebuild {}

#[derive(Hash, Eq, PartialEq)]
enum Reg {
    Rax,
}

fn twice<'p, K>(b: &mut BlockBuilder<'p, K>, x: Int<'p, K, i64>) -> Result<Int<'p, K, i64>, Emit> {
    b.int_add(x, x)
}

fn main() {
    let mut jobs = Vec::new();
    for _ in 0..2 {
        jobs.push(Graph::new().unwrap());
    }
    let [first, second] = &mut jobs[..] else {
        unreachable!()
    };

    let mut lift = BuilderContext::<Lift>::acquire().unwrap();
    let mut rebuild = BuilderContext::<Rebuild>::acquire().unwrap();
    assert!(matches!(
        BuilderContext::<Lift>::acquire(),
        Err(Acquire::Busy)
    ));
    let mut regs = first.values();
    let mut a = first.entry(&mut lift);
    let mut b = second.entry(&mut rebuild);
    let x = a.arg();
    let y = b.arg();
    let sum = b.int_add(y, y).unwrap();
    let next = a.with_position(|w| twice(w, x)).unwrap();
    let last = a.int_add(x, next).unwrap();
    let mut local_regs = a.bind(&mut regs).unwrap();
    local_regs.set(Reg::Rax, last).unwrap();
    assert!(matches!(b.bind(&mut regs), Err(Lookup::Foreign)));
    let id = last.id();
    assert!(matches!(b.admit(id), Err(Lookup::Foreign)));
    assert_ne!(id, sum.id());

    // The same builder context can work on a different job in between.
    let mut interim = second.entry(&mut lift);
    let z = interim.arg();
    let _ = twice(&mut interim, z).unwrap();
    assert!(matches!(interim.admit(id), Err(Lookup::Foreign)));
    let mut again = first.entry(&mut lift);
    let regs_again = again.bind(&mut regs).unwrap();
    let local = regs_again.get(&Reg::Rax).unwrap();
    assert_eq!(local.id(), id);
    let result = twice(&mut again, local).unwrap().id();

    first.with_entry(|w| {
        let live = w.admit(result).unwrap();
        let saved = w.bind(&mut regs).unwrap().get(&Reg::Rax).unwrap();
        assert_eq!(saved.id(), id);
        second.with_entry(|v| {
            let z = v.arg();
            let _ok = twice(v, z).unwrap();
        });
        let _reuse = twice(w, live).unwrap();
    });
    let _next_job = second.entry(&mut lift);
    drop(lift);
    let _available = BuilderContext::<Lift>::acquire().unwrap();
    println!("Ordinary and scoped reads matched after switching jobs")
}
