// Private typed projections only, over an admitted, coherent immutable visit.
// Inputs are the previous experiment's one-width local coordinates.
use std::hint::black_box as opaque;
struct AddPair<'g>(&'g [Edge; 2]);
impl AddPair<'_> {
    fn lhs(&self) -> K {
        self.0[0].def
    }
    fn rhs(&self) -> K {
        self.0[1].def
    }
}
enum Known<'g> {
    Sum(AddPair<'g>),
    Exit(K),
}
fn classify(r: &Row) -> Result<Known<'_>> {
    match r.op {
        Code::Add => Ok(Known::Sum(AddPair(&r.inputs))),
        Code::Ret => Ok(Known::Exit(r.inputs[0].def)),
        _ => Err(Unavailable),
    }
}
fn read(g: &Body, s: &str, n: usize, ids: &[Id]) -> Result<usize> {
    if g.pending {
        return Err(Interrupted);
    }
    let mut seen = 0;
    match s {
        "users" => return g.uses(0),
        "random" | "resolve" => {
            for &id in ids {
                opaque(g.view(id)?);
                seen += 1
            }
        }
        "raw" => {
            for j in 2..g.pool.len() {
                let row = g.pool.read(pack(j)?)?;
                opaque(row.op);
                seen += 1;
            }
        }
        "bits" | "hash" | "sparse" => {
            let mut todo = vec![g.tail];
            let mut map = std::collections::HashSet::new();
            let mut masks = Vec::new();
            let mut sparse = Vec::new();
            let mut dense = Vec::new();
            if s == "bits" {
                masks.resize(g.pool.len().div_ceil(64), 0u64);
            }
            if s == "sparse" {
                sparse.resize(g.pool.len(), 0usize)
            }
            while let Some(k) = todo.pop() {
                let i = k as usize;
                let fresh = if s == "bits" {
                    let w = masks.get_mut(i / 64).ok_or(Corrupt)?;
                    let mask = 1u64 << (i % 64);
                    let fresh = *w & mask == 0;
                    *w |= mask;
                    fresh
                } else if s == "sparse" {
                    let pos = sparse.get_mut(i).ok_or(Corrupt)?;
                    if dense.get(*pos) == Some(&k) {
                        false
                    } else {
                        *pos = dense.len();
                        dense.push(k);
                        true
                    }
                } else {
                    map.insert(k)
                };
                if fresh {
                    seen += 1;
                    let r = g.pool.read(k)?;
                    for e in r.inputs.iter().take(r.op.arity()) {
                        todo.push(e.def);
                    }
                }
            }
        }
        _ => {
            // First add is pinned by construction of this fixture, including churn.
            let mut k = pack(2)?;
            while k != 0 {
                let row = g.pool.read(k)?;
                match s {
                    "fixed" => match classify(row)? {
                        Known::Sum(add) => {
                            opaque(add.lhs());
                            opaque(add.rhs());
                            seen += 2
                        }
                        Known::Exit(x) => {
                            opaque(x);
                            seen += 1
                        }
                    },
                    "roles" => {
                        for (role, e) in row.inputs.iter().take(row.op.arity()).enumerate() {
                            opaque((role, e.def));
                            seen += 1;
                        }
                    }
                    "scan" | "churn" => {
                        opaque(row.op);
                        seen += 1;
                    }
                    _ => return Err(Unavailable),
                }
                k = row.links[1];
            }
        }
    }
    opaque(n);
    Ok(seen)
}
fn bench(s: &str, n: usize, r: usize, out: Option<&str>) -> Result<Trace> {
    let (task, shape) = s.split_once('_').ok_or(Unavailable)?;
    let t0 = tick();
    let mut g = Body::new(64)?;
    let a = g.id(0)?;
    let y = g.id(1)?;
    g.visit(|mut b| {
        let x = b.resolve(a)?;
        let init = b.resolve(y)?;
        let mut v = init;
        for _ in 0..n {
            v = b.add(
                if shape == "star" { x } else { v },
                if shape == "star" { init } else { x },
            )?;
        }
        if task == "churn" {
            return Ok(());
        }
        b.ret(if shape == "add" { v } else { init })
    })?;
    if task == "churn" {
        for j in (3..n + 2).step_by(2) {
            let id = g.id(pack(j)?)?;
            let st = g.snapshot()?;
            g.change(st, id, None)?;
        }
        g.visit(|mut b| {
            let x = b.resolve(a)?;
            let init = b.resolve(y)?;
            for _ in 0..n / 2 {
                b.add(x, init)?;
            }
            b.ret(init)
        })?;
    }
    let t1 = tick();
    inspect(&g, true)?;
    let t2 = tick();
    let mut ids = Vec::new();
    if matches!(task, "resolve" | "random") {
        for j in 2..g.pool.len() {
            ids.push(g.id(pack(j)?)?);
        }
        if task == "random" {
            let mut x = 1u32;
            for j in 1..ids.len() {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                ids.swap(j, x as usize % (j + 1));
            }
        }
    }
    let t3 = tick();
    let mut uses = 0;
    if task == "dce" {
        // Visit live instructions in order and drain newly unused sums.
        let mut k = 2;
        let mut stack = Vec::new();
        while k != 0 || !stack.is_empty() {
            let here = if k != 0 {
                k
            } else {
                stack.pop().ok_or(Corrupt)?
            };
            let row = *g.pool.read(here)?;
            if k != 0 {
                k = row.links[1]
            }
            if row.op == Code::Add && row.head == 0 {
                let id = g.id(here)?;
                let st = g.snapshot()?;
                g.change(st, id, None)?;
                for e in row.inputs {
                    if e.def >= 2 && g.pool.read(e.def)?.head == 0 {
                        stack.push(e.def);
                    }
                }
            }
        }
    } else {
        for _ in 0..r {
            uses += read(opaque(&g), task, n, &ids)?;
        }
    }
    let t4 = tick();
    let (count, _) = inspect(&g, true)?;
    let t5 = tick();
    if task == "dce" {
        assert_eq!(count, 1)
    } else {
        assert_eq!(count, n + 1)
    }
    let mut txt = String::new();
    render(&g, 0, &mut txt)?;
    let bytes = opaque(txt.len());
    if let Some(f) = out {
        std::fs::write(f, &txt).unwrap()
    }
    let t6 = tick();
    drop((g, txt, ids));
    let t7 = tick();
    Ok(Trace {
        count,
        uses,
        bytes,
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
    })
}
fn main() {
    serve(|s, n, g, _, o| bench(s, n, g, o).unwrap())
}
