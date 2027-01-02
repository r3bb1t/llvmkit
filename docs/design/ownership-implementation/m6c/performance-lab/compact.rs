//! Experimental one-block i64 kernel. Only the harness and independent oracle assert.
#![forbid(unsafe_code)]
#![allow(dead_code)]
mod timer;
use std::collections::HashMap;
use std::fmt::Write;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use timer::{Trace, serve, tick};
type Result<T> = std::result::Result<T, Fault>;
#[derive(Debug, PartialEq)]
enum Fault {
    Storage,
    Owner,
    Dead,
    Closed,
    Corrupt,
    Interrupted,
    Stale,
    InUse,
    Unavailable,
}
use Fault::*;

// Table always prepares before committing. A page may be empty after refusal.
#[derive(Default)]
struct Table<T> {
    #[cfg(not(pages))]
    data: Vec<T>,
    #[cfg(pages)]
    data: Vec<Vec<T>>,
    #[cfg(pages)]
    len: usize,
}
const PAGE: usize = 256;
impl<T> Table<T> {
    #[cfg(not(pages))]
    fn len(&self) -> usize {
        self.data.len()
    }
    #[cfg(pages)]
    fn len(&self) -> usize {
        self.len
    }
    #[cfg(not(pages))]
    fn get(&self, i: usize) -> Result<&T> {
        self.data.get(i).ok_or(Corrupt)
    }
    #[cfg(pages)]
    fn get(&self, i: usize) -> Result<&T> {
        self.data
            .get(i / PAGE)
            .and_then(|b| b.get(i % PAGE))
            .ok_or(Corrupt)
    }
    #[cfg(not(pages))]
    fn at(&mut self, i: usize) -> Result<&mut T> {
        self.data.get_mut(i).ok_or(Corrupt)
    }
    #[cfg(pages)]
    fn at(&mut self, i: usize) -> Result<&mut T> {
        self.data
            .get_mut(i / PAGE)
            .and_then(|b| b.get_mut(i % PAGE))
            .ok_or(Corrupt)
    }
    #[cfg(not(pages))]
    fn prepare(&mut self) -> Result<()> {
        self.data.try_reserve(1).map_err(|_| Storage)
    }
    #[cfg(pages)]
    fn prepare(&mut self) -> Result<()> {
        self.len.checked_add(1).ok_or(Storage)?;
        if self.len / PAGE == self.data.len() {
            let mut chunk = Vec::new();
            chunk.try_reserve_exact(PAGE).map_err(|_| Storage)?;
            self.data.try_reserve(1).map_err(|_| Storage)?;
            self.data.push(chunk);
        }
        Ok(())
    }
    #[cfg(not(pages))]
    fn append(&mut self, x: T) -> Result<()> {
        if self.data.len() == self.data.capacity() {
            return Err(Corrupt);
        }
        self.data.push(x);
        Ok(())
    }
    #[cfg(pages)]
    fn append(&mut self, x: T) -> Result<()> {
        let page = self.data.last_mut().ok_or(Corrupt)?;
        if page.len() == page.capacity() {
            return Err(Corrupt);
        }
        page.push(x);
        self.len = self.len.checked_add(1).ok_or(Corrupt)?;
        Ok(())
    }
}
// Links are occurrence IDs, 2 * user + side. 0 is null. Parameters have no edges.
#[derive(Default, Copy, Clone, Debug, PartialEq)]
struct Edge {
    def: usize,
    prev: usize,
    next: usize,
}
#[derive(Default, Copy, Clone, Debug, PartialEq)]
enum Op {
    #[default]
    Arg,
    Add,
    Return,
    Literal(i64),
    Gone,
}
impl Op {
    fn arity(self) -> usize {
        match self {
            Self::Add => 2,
            Self::Return => 1,
            _ => 0,
        }
    }
}
#[derive(Default)]
struct Row {
    #[cfg(not(split))]
    head: usize,
    op: Op,
    left: Edge,
    right: Edge,
}
#[derive(Copy, Clone, Debug, PartialEq)]
struct Id64 {
    owner: u64,
    slot: usize,
}
#[derive(Copy, Clone)]
struct I64<'p> {
    slot: usize,
    literal: Option<i64>,
    brand: PhantomData<fn(&'p ()) -> &'p ()>,
}
#[derive(Copy, Clone)]
struct Target {
    stamp: u64,
    id: Id64,
}
struct Graph {
    rows: Table<Row>,
    #[cfg(split)]
    heads: Table<usize>,
    owner: u64,
    constants: HashMap<i64, usize>,
    frozen: bool,
    interrupted: bool,
    stamp: u64,
    current: Option<u64>,
    #[cfg(test)]
    interrupt: bool,
}
struct Entry<'a, 'p> {
    g: &'a mut Graph,
    brand: PhantomData<fn(&'p ()) -> &'p ()>,
}
impl Graph {
    fn new() -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let owner = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
            .map_err(|_| Owner)?;
        let mut g = Graph {
            rows: Table::default(),
            #[cfg(split)]
            heads: Table::default(),
            owner,
            constants: HashMap::new(),
            frozen: false,
            interrupted: false,
            current: None,
            stamp: 0,
            #[cfg(test)]
            interrupt: false,
        };
        for _ in 0..2 {
            g.prepare()?;
            g.install(Row::default())?;
        }
        Ok(g)
    }
    #[cfg(split)]
    fn head(&self, i: usize) -> Result<usize> {
        Ok(*self.heads.get(i)?)
    }
    #[cfg(not(split))]
    fn head(&self, i: usize) -> Result<usize> {
        Ok(self.rows.get(i)?.head)
    }
    #[cfg(split)]
    fn head_mut(&mut self, i: usize) -> Result<&mut usize> {
        self.heads.at(i)
    }
    #[cfg(not(split))]
    fn head_mut(&mut self, i: usize) -> Result<&mut usize> {
        Ok(&mut self.rows.at(i)?.head)
    }
    fn edge(&self, k: usize) -> Result<&Edge> {
        let row = self.rows.get(k / 2)?;
        Ok(if k % 2 == 0 { &row.left } else { &row.right })
    }
    fn edge_mut(&mut self, k: usize) -> Result<&mut Edge> {
        let row = self.rows.at(k / 2)?;
        Ok(if k % 2 == 0 {
            &mut row.left
        } else {
            &mut row.right
        })
    }
    fn prepare(&mut self) -> Result<()> {
        self.rows.prepare()?;
        #[cfg(split)]
        self.heads.prepare()?;
        Ok(())
    }
    fn install(&mut self, row: Row) -> Result<()> {
        #[cfg(split)]
        self.heads.append(0)?;
        self.rows.append(row)
    }
    fn ready(&self) -> Result<()> {
        if self.interrupted {
            Err(Interrupted)
        } else {
            Ok(())
        }
    }
    fn begin(&mut self) {
        self.interrupted = true;
        self.current = None;
    }
    fn link(&mut self, k: usize, d: usize) -> Result<Edge> {
        let h = self.head_mut(d)?;
        let old = *h;
        *h = k;
        if old != 0 {
            self.edge_mut(old)?.prev = k
        }
        Ok(Edge {
            def: d,
            prev: 0,
            next: old,
        })
    }
    // Install first so that the second occurrence may refer back to the first.
    fn publish(&mut self, op: Op, a: usize, b: usize) -> Result<usize> {
        self.ready()?;
        let i = self.rows.len();
        let k = i.checked_mul(2).ok_or(Storage)?;
        self.prepare()?;
        self.begin();
        self.install(Row {
            op,
            ..Row::default()
        })?;
        if op.arity() != 0 {
            let l = self.link(k, a)?;
            self.rows.at(i)?.left = l;
            #[cfg(test)]
            if self.interrupt {
                panic!("injected after lhs")
            }
        }
        if op == Op::Add {
            let r = self.link(k | 1, b)?;
            self.rows.at(i)?.right = r;
        }
        self.interrupted = false;
        Ok(i)
    }
    fn id(&self, slot: usize) -> Id64 {
        Id64 {
            owner: self.owner,
            slot,
        }
    }
    fn live(&self, id: Id64) -> Result<Op> {
        self.ready()?;
        if id.owner != self.owner {
            return Err(Owner);
        }
        match self.rows.get(id.slot)?.op {
            Op::Gone | Op::Return => Err(Dead),
            kind => Ok(kind),
        }
    }
    fn edit_target(&mut self, id: Id64) -> Result<Target> {
        if self.live(id)? != Op::Add {
            return Err(Dead);
        }
        if self.current.is_none() {
            self.stamp = self.stamp.checked_add(1).ok_or(Storage)?;
            self.current = Some(self.stamp)
        }
        Ok(Target {
            stamp: self.stamp,
            id,
        })
    }
    fn unlink(&mut self, k: usize) -> Result<()> {
        let e = *self.edge(k)?;
        if e.next != 0 {
            self.edge_mut(e.next)?.prev = e.prev
        }
        if e.prev != 0 {
            self.edge_mut(e.prev)?.next = e.next
        } else {
            *self.head_mut(e.def)? = e.next
        }
        Ok(())
    }
    fn edit(&mut self, t: Target, rhs: Option<Id64>) -> Result<()> {
        self.ready()?;
        if self.current != Some(t.stamp) {
            return Err(Stale);
        }
        if self.live(t.id)? != Op::Add {
            return Err(Dead);
        }
        let i = t.id.slot;
        let k = i.checked_mul(2).ok_or(Corrupt)?;
        if let Some(new) = rhs {
            let op = self.live(new)?;
            if new.slot >= i && !matches!(op, Op::Literal(_)) {
                return Err(Unavailable);
            }
            self.begin();
            self.unlink(k | 1)?;
            let r = self.link(k | 1, new.slot)?;
            self.rows.at(i)?.right = r;
        } else {
            if self.head(i)? != 0 {
                return Err(InUse);
            }
            self.begin();
            self.unlink(k)?;
            self.unlink(k | 1)?;
            self.rows.at(i)?.op = Op::Gone;
        }
        self.interrupted = false;
        Ok(())
    }
    fn visit<T>(&mut self, f: impl for<'p> FnOnce(Entry<'_, 'p>) -> Result<T>) -> Result<T> {
        self.ready()?;
        if self.frozen {
            return Err(Closed);
        }
        f(Entry {
            g: self,
            brand: PhantomData,
        })
    }
    fn uses(&self, d: usize) -> Result<usize> {
        self.ready()?;
        let mut k = self.head(d)?;
        let mut count = 0usize;
        while k != 0 {
            count = count.checked_add(1).ok_or(Corrupt)?;
            if count / 2 >= self.rows.len() {
                return Err(Corrupt);
            }
            k = self.edge(k)?.next;
        }
        Ok(count)
    }
}
impl<'p> Entry<'_, 'p> {
    fn admitted(i: usize, c: Option<i64>) -> I64<'p> {
        I64 {
            slot: i,
            literal: c,
            brand: PhantomData,
        }
    }
    fn resolve(&self, id: Id64) -> Result<I64<'p>> {
        let op = self.g.live(id)?;
        Ok(Self::admitted(
            id.slot,
            if let Op::Literal(v) = op {
                Some(v)
            } else {
                None
            },
        ))
    }
    fn keep(&self, x: I64<'p>) -> Id64 {
        self.g.id(x.slot)
    }
    fn literal(&mut self, c: i64) -> Result<I64<'p>> {
        self.g.ready()?;
        if let Some(&slot) = self.g.constants.get(&c) {
            return Ok(Self::admitted(slot, Some(c)));
        }
        self.g.constants.try_reserve(1).map_err(|_| Storage)?;
        let i = self.g.publish(Op::Literal(c), 0, 0)?;
        self.g.constants.insert(c, i);
        Ok(Self::admitted(i, Some(c)))
    }
    fn int_add(&mut self, x: I64<'p>, y: I64<'p>) -> Result<I64<'p>> {
        if let (Some(a), Some(b)) = (x.literal, y.literal) {
            return self.literal(a.wrapping_add(b));
        }
        let i = self.g.publish(Op::Add, x.slot, y.slot)?;
        Ok(Self::admitted(i, None))
    }
    fn ret(self, x: I64<'p>) -> Result<()> {
        self.g.publish(Op::Return, x.slot, 0)?;
        self.g.frozen = true;
        Ok(())
    }
}

// Independent test harness. Reconstruct the edge set from roles, also check the
// inverse ordering on graphs built only by appending. Explicit edits tested below.
fn audit(g: &Graph, ordered: bool) -> Result<usize> {
    g.ready()?;
    let n = g.rows.len();
    let mut seen = vec![false; n * 2];
    let mut count = 0;
    for i in 0..n {
        let mut k = g.head(i)?;
        let mut later = 0;
        while k != 0 {
            assert!(k >= 4 && k / 2 < n && !seen[k]);
            let edge = g.edge(k)?;
            assert_eq!(edge.def, i);
            assert_eq!(edge.prev, later);
            if ordered && later != 0 {
                assert!(k < later)
            }
            seen[k] = true;
            later = k;
            k = edge.next;
        }
    }
    for i in 0..n {
        let row = g.rows.get(i)?;
        let arity = match row.op {
            Op::Arg => {
                assert!(i < 2);
                0
            }
            Op::Return => {
                assert!(g.frozen && i + 1 == n);
                1
            }
            Op::Add => 2,
            Op::Gone => 0,
            Op::Literal(c) => {
                assert_eq!(g.constants.get(&c), Some(&i));
                0
            }
        };
        if arity > 0 {
            count += 1;
        }
        for (role, occ) in [row.left, row.right].iter().enumerate() {
            assert_eq!(seen[2 * i + role], role < arity);
            if role < arity {
                let def = g.rows.get(occ.def)?;
                assert!(
                    matches!(def.op, Op::Literal(_))
                        || (occ.def < i && matches!(def.op, Op::Add | Op::Arg))
                );
            }
        }
    }
    if g.frozen {
        assert_eq!(g.rows.get(n - 1)?.op, Op::Return)
    }
    Ok(count)
}
fn render(g: &Graph) -> Result<String> {
    g.ready()?;
    let mut text = String::from("define i64 @f0(i64 %0, i64 %1) {\nentry:\n");
    let mut number = 0;
    let mut nums = vec![0; g.rows.len()];
    for i in 0..g.rows.len() {
        let r = g.rows.get(i)?;
        let input = |out: &mut String, d: usize| -> Result<()> {
            if let Op::Literal(c) = g.rows.get(d)?.op {
                write!(out, "{c}").unwrap()
            } else {
                write!(out, "%{}", nums[d]).unwrap()
            }
            Ok(())
        };
        match r.op {
            Op::Add => {
                write!(text, "  %{number} = add i64 ").unwrap();
                input(&mut text, r.left.def)?;
                text.push_str(", ");
                input(&mut text, r.right.def)?;
                text.push('\n');
            }
            Op::Return => {
                text.push_str("  ret i64 ");
                input(&mut text, r.left.def)?;
                text.push('\n');
                continue;
            }
            Op::Arg => {}
            _ => continue,
        }
        nums[i] = number;
        number += 1;
    }
    text.push_str("}\n");
    Ok(text)
}
fn bench(s: &str, n: usize, groups: usize, chunk: usize, out: Option<&str>) -> Result<Trace> {
    assert_eq!(groups, 1);
    let t0 = tick();
    let mut graph = Graph::new()?;
    let x = graph.id(0);
    let mut a = x;
    let mut v = graph.id(1);
    let t1 = tick();
    for start in (0..n).step_by(chunk) {
        let range = start..(start + chunk).min(n);
        (a, v) = graph.visit(|mut b| {
            let x = b.resolve(x)?;
            let mut a = b.resolve(a)?;
            let mut v = b.resolve(v)?;
            match s {
                "high" => {
                    for _ in range {
                        v = b.int_add(x, v)?
                    }
                }
                "bounded" => {
                    for _ in range {
                        let z = b.int_add(a, v)?;
                        a = v;
                        v = z
                    }
                }
                "repeat" => {
                    for _ in range {
                        v = b.int_add(v, v)?
                    }
                }
                "literal" => {
                    for i in range {
                        let c = b.literal((i + 1) as i64)?;
                        v = b.int_add(v, c)?
                    }
                }
                "fold" => {
                    for i in range {
                        let c = b.literal((i + 1) as i64)?;
                        let d = b.literal(7)?;
                        v = b.int_add(c, d)?
                    }
                }
                _ => panic!("harness case"),
            }
            Ok((b.keep(a), b.keep(v)))
        })?;
    }
    let t2 = tick();
    graph.visit(|b| {
        let v = b.resolve(v)?;
        b.ret(v)
    })?;
    let t3 = tick();
    let uses = graph.uses(0)?;
    let count = (0..graph.rows.len())
        .filter(|&i| matches!(graph.rows.get(i).unwrap().op, Op::Add | Op::Return))
        .count();
    let t4 = tick();
    assert_eq!(audit(&graph, true)?, count);
    let t5 = tick();
    let text = std::hint::black_box(render(&graph)?);
    let bytes = text.len();
    let t6 = tick();
    if let Some(path) = out {
        std::fs::write(path, &text).unwrap()
    }
    drop(text);
    drop(graph);
    let t7 = tick();
    Ok(Trace {
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
        count,
        uses,
        bytes,
    })
}
fn main() {
    eprintln!(
        "row {} align {} edge {} graph {} id {} local {}",
        size_of::<Row>(),
        align_of::<Row>(),
        size_of::<Edge>(),
        size_of::<Graph>(),
        size_of::<Id64>(),
        size_of::<I64>()
    );
    serve(|s, n, g, c, o| bench(s, n, g, c, o).unwrap())
}
#[test]
fn edits_and_identity() -> Result<()> {
    let mut g = Graph::new()?;
    let x = g.id(0);
    let y = g.id(1);
    let foreign = Graph::new()?.id(0);
    assert_eq!(g.live(foreign), Err(Owner));
    let z = g.visit(|mut b| {
        let p = b.resolve(x)?;
        let q = b.int_add(p, p)?;
        Ok(b.keep(q))
    })?;
    let t = g.edit_target(z)?;
    assert_eq!(g.uses(0)?, 2);
    assert_eq!(audit(&g, true)?, 1);
    assert_eq!(g.edit(t, Some(z)), Err(Unavailable));
    g.edit(t, Some(y))?;
    assert_eq!(g.edit(t, None), Err(Stale));
    assert_eq!(g.uses(0)?, 1);
    audit(&g, false)?;
    let another = g.visit(|mut b| {
        let v = b.resolve(z)?;
        let next = b.int_add(v, v)?;
        Ok(b.keep(next))
    })?;
    let old = g.edit_target(z)?;
    assert_eq!(g.edit(old, None), Err(InUse));
    for id in [another, z] {
        let target = g.edit_target(id)?;
        g.edit(target, None)?;
        assert_eq!(g.live(id), Err(Dead));
        audit(&g, false)?;
    }
    g.visit(|mut b| {
        let c = b.literal(i64::MAX)?;
        let r = b.int_add(c, c)?;
        assert_eq!(r.literal, Some(-2));
        b.ret(r)
    })?;
    assert_eq!(g.visit(|_| Ok(())), Err(Closed));
    assert_eq!(audit(&g, true)?, 1);
    assert!(render(&g)?.contains("ret i64 -2"));
    Ok(())
}
#[test]
fn interruption() -> Result<()> {
    let mut g = Graph::new()?;
    let x = g.id(0);
    let _ = g.visit(|mut b| {
        let x = b.resolve(x)?;
        b.int_add(x, x)?;
        std::mem::forget(b);
        Ok(())
    });
    assert_eq!(g.uses(0)?, 2);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = g.visit::<()>(|mut b| {
            let x = b.resolve(x)?;
            b.int_add(x, x)?;
            panic!("downstream")
        });
    }));
    assert!(result.is_err());
    assert_eq!(audit(&g, true)?, 2);
    g.interrupt = true;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        g.visit(|mut b| {
            let x = b.resolve(x)?;
            b.int_add(x, x)?;
            Ok(())
        })
    }));
    assert!(result.is_err());
    assert_eq!(g.live(x), Err(Interrupted));
    assert_eq!(g.uses(0), Err(Interrupted));
    assert_eq!(audit(&g, true), Err(Interrupted));
    Ok(())
}
