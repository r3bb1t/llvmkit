use rustix::time::{ClockId, clock_gettime};
use std::io::{self, BufRead, Write};

#[derive(Clone, Copy)]
pub struct Stamp(u64, u64);
pub fn tick() -> Stamp {
    fn ns(c: ClockId) -> u64 {
        let v = clock_gettime(c);
        v.tv_sec as u64 * 1_000_000_000 + v.tv_nsec as u64
    }
    Stamp(ns(ClockId::Monotonic), ns(ClockId::ThreadCPUTime))
}
pub struct Trace {
    pub phases: [Stamp; 8],
    pub count: usize,
    pub uses: usize,
    pub bytes: usize,
}
pub fn serve(mut run: impl FnMut(&str, usize, usize, usize, Option<&str>) -> Trace) {
    let out = std::env::args().nth(1);
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut words = line.split_whitespace();
        let shape = words.next().unwrap();
        let mut num = || words.next().unwrap().parse::<usize>().unwrap();
        let x = run(shape, num(), num(), num(), out.as_deref());
        let mut s = format!("{} {} {}", x.count, x.uses, x.bytes);
        use std::fmt::Write as _;
        for pair in x.phases.windows(2) {
            write!(
                &mut s,
                " {} {}",
                pair[1].0 - pair[0].0,
                pair[1].1 - pair[0].1
            )
            .unwrap();
        }
        println!("{s}");
        io::stdout().flush().unwrap();
    }
}
