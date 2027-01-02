// Owner-private fact. Count occurrences of the first formal, including duplicates.
// Every publication for this domain goes through this owner. No IDs are cache keys.
struct Tracked {
    graph: Body,
    count: Option<usize>,
    target: Id,
}
#[derive(Clone, Copy, PartialEq)]
enum Policy {
    Clear,
    Local,
    Delta,
}
impl Tracked {
    fn create(n: usize) -> Result<Self> {
        let mut g = Body::new(64)?;
        let a = g.id(0)?;
        let b = g.id(1)?;
        let target = g.visit(|mut w| {
            let x = w.resolve(a)?;
            let y = w.resolve(b)?;
            for _ in 1..n {
                w.add(x, y)?;
            }
            let last = w.add(x, y)?;
            let id = w.keep(last)?;
            w.ret(y)?;
            Ok(id)
        })?;
        Ok(Self {
            graph: g,
            count: None,
            target,
        })
    }
    fn replace(&mut self, new: K, p: Policy) -> Result<()> {
        let g = &mut self.graph;
        let target = self.target;
        let current = g.view(target)?;
        let from = current.inputs[1].def;
        let replacement = g.id(new)?;
        let t = g.snapshot()?;
        // The prospective delta is private until the structural edit succeeds.
        let next = match (self.count, p) {
            (Some(x), Policy::Delta) => Some(
                x.checked_sub(usize::from(from == 0))
                    .and_then(|x| x.checked_add(usize::from(new == 0)))
                    .ok_or(Corrupt)?,
            ),
            _ => None,
        };
        self.count = None;
        g.change(t, target, Some(replacement))?;
        self.count = next;
        Ok(())
    }
    fn query(&mut self, runs: &mut usize) -> Result<usize> {
        if self.graph.pending {
            return Err(Interrupted);
        }
        if let Some(n) = self.count {
            return Ok(n);
        }
        let n = self.graph.uses(0)?;
        *runs = runs.checked_add(1).ok_or(Storage)?;
        self.count = Some(n);
        Ok(n)
    }
}
fn test(s: &str, n: usize, steps: usize, bodies: usize, out: bool) -> Result<Trace> {
    let t0 = tick();
    let mut app = (0..bodies)
        .map(|_| Tracked::create(n))
        .collect::<Result<Vec<_>>>()?;
    let t1 = tick();
    for x in &app {
        inspect(&x.graph, true)?;
    }
    let t2 = tick();
    let mut runs = 0usize;
    for x in &mut app {
        assert_eq!(x.query(&mut runs)?, n);
    }
    let policy = if cfg!(delta) {
        Policy::Delta
    } else if cfg!(local) {
        Policy::Local
    } else {
        Policy::Clear
    };
    let t3 = tick();
    let mut digest = 0usize;
    for i in 0..steps {
        let j = if s == "hot" { 0 } else { i % bodies };
        let rhs = if s == "hot" { i % 2 } else { (i / bodies) % 2 };
        if policy == Policy::Clear {
            for x in &mut app {
                x.count = None;
            }
        }
        app.get_mut(j).ok_or(Corrupt)?.replace(pack(rhs)?, policy)?;
        for x in &mut app {
            let actual = x.query(&mut runs)?;
            digest = digest.rotate_left(7) ^ std::hint::black_box(actual);
            if out {
                assert_eq!(actual, x.graph.uses(0)?);
            }
        }
    }
    let t4 = tick();
    for x in &app {
        inspect(&x.graph, false)?;
        assert_eq!(x.count, Some(x.graph.uses(0)?));
    }
    let t5 = tick();
    if out {
        let first = app.first_mut().ok_or(Corrupt)?;
        let saved = first.count;
        assert_eq!(first.replace(first.target.slot, policy), Err(Unavailable));
        assert_eq!(first.count, None);
        let mut extra = 0;
        assert_eq!(Some(first.query(&mut extra)?), saved);
        eprintln!("{s} {n} {steps} {bodies} computations {runs} digest {digest}");
    }
    let t6 = tick();
    drop(app);
    let t7 = tick();
    Ok(Trace {
        count: n * bodies,
        uses: digest,
        bytes: runs,
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
    })
}
fn main() {
    serve(|s, n, g, c, o| test(s, n, g, if c == 0 { 8 } else { c }, o.is_some()).unwrap())
}
