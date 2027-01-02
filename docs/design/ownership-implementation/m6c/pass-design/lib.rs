//! Research subset. Exact i64 unary functions, direct loads/calls, total addition,
//! one entry, optionally a repeated edge and PHI. No public raw module editing.
#![forbid(unsafe_code)]
use std::sync::atomic::{AtomicU64, Ordering};
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Foreign,
    Dead,
    Role,
    Stale,
    Unavailable,
    Incomplete,
    AddressTaken,
    Sealed,
    Interrupted,
    Storage,
    Invariant,
}
pub type Result<T> = std::result::Result<T, Error>;
use Error::*;
fn inc(n: u64) -> Result<u64> {
    n.checked_add(1).ok_or(Storage)
}
fn push<T>(v: &mut Vec<T>, x: T) -> Result<()> {
    v.try_reserve(1).map_err(|_| Storage)?;
    v.push(x);
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Function {
    root: u64,
    i: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Global {
    root: u64,
    i: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Int {
    f: Function,
    i: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    site: Int,
    stamp: u64,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Use {
    Left(usize),
    Right(usize),
    Argument(usize),
    Return,
    First,
    Second,
}
#[derive(Clone, Copy, Debug)]
enum Op {
    Arg,
    Literal(i64),
    Add(Int, Int),
    Load(Global),
    Call(Function, Int),
}
#[derive(Clone, Copy, Debug)]
enum Exit {
    Open,
    Ret(Int),
    Join(Int),
}
struct Node {
    op: Option<Op>,
    uses: Vec<Use>,
    left_stamp: u64,
}
struct Body {
    id: Function,
    nodes: Vec<Node>,
    pins: Vec<usize>,
    exit: Exit,
    body: u64,
    cfg: u64,
}
impl Body {
    fn handle(&self, i: usize) -> Int {
        Int { f: self.id, i }
    }
    fn get(&self, v: Int) -> Result<&Node> {
        if v.f != self.id {
            return Err(Foreign);
        }
        self.nodes.get(v.i).filter(|x| x.op.is_some()).ok_or(Dead)
    }
    fn op(&self, v: Int) -> Result<Op> {
        self.get(v)?.op.ok_or(Dead)
    }
    fn node(&mut self, v: Int) -> Result<&mut Node> {
        if v.f != self.id {
            return Err(Foreign);
        }
        self.nodes
            .get_mut(v.i)
            .filter(|x| x.op.is_some())
            .ok_or(Dead)
    }
    fn register(&mut self, v: Int, r: Use) -> Result<()> {
        push(&mut self.node(v)?.uses, r)
    }
    fn remove(&mut self, v: Int, r: Use) -> Result<()> {
        let uses = &mut self.node(v)?.uses;
        let j = uses.iter().position(|x| *x == r).ok_or(Invariant)?;
        // position on this exact exclusive list proves j < len.
        uses.remove(j);
        Ok(())
    }
    fn insert(&mut self, op: Op, stamp: u64) -> Result<Int> {
        let i = self.nodes.len();
        push(
            &mut self.nodes,
            Node {
                op: Some(op),
                uses: Vec::new(),
                left_stamp: stamp,
            },
        )?;
        match op {
            Op::Add(a, b) => {
                self.register(a, Use::Left(i))?;
                self.register(b, Use::Right(i))?;
            }
            Op::Call(_, a) => self.register(a, Use::Argument(i))?,
            _ => (),
        }
        Ok(self.handle(i))
    }
    fn retire(&mut self, v: Int) -> Result<()> {
        let Op::Add(a, b) = self.op(v)? else {
            return Err(Role);
        };
        if !self.get(v)?.uses.is_empty() {
            return Err(Invariant);
        }
        self.remove(a, Use::Left(v.i))?;
        self.remove(b, Use::Right(v.i))?;
        self.node(v)?.op = None;
        Ok(())
    }
    // Called with matching live operands and established earlier placement.
    fn route(&mut self, old: Int, r: Use, new: Int, t: u64) -> Result<()> {
        let (cell, stamp) = match r {
            Use::Left(i) | Use::Right(i) | Use::Argument(i) => {
                let x = self.node(self.handle(i))?;
                let op = x.op.as_mut().ok_or(Dead)?;
                match (op, r) {
                    (Op::Add(a, _), Use::Left(_)) => (a, Some(&mut x.left_stamp)),
                    (Op::Add(_, b), Use::Right(_)) | (Op::Call(_, b), Use::Argument(_)) => {
                        (b, None)
                    }
                    _ => return Err(Invariant),
                }
            }
            Use::Return => match &mut self.exit {
                Exit::Ret(a) => (a, None),
                _ => return Err(Invariant),
            },
            // One PHI, two identical incoming edges. Neither half can change alone.
            Use::First | Use::Second => {
                let Exit::Join(a) = self.exit else {
                    return Err(Invariant);
                };
                if a != old {
                    return Err(Invariant);
                }
                self.exit = Exit::Join(new);
                for edge in [Use::First, Use::Second] {
                    self.remove(old, edge)?;
                    self.register(new, edge)?;
                }
                return Ok(());
            }
        };
        if *cell != old {
            return Err(Invariant);
        }
        *cell = new;
        if let Some(stamp) = stamp {
            *stamp = t;
        }
        self.remove(old, r)?;
        self.register(new, r)
    }
}
struct Data {
    value: i64,
    version: u64,
}
struct Graph {
    root: u64,
    clock: u64,
    pending: bool,
    fs: Vec<Body>,
    gs: Vec<Data>,
    table: Vec<Function>,
}
impl Graph {
    fn clean(&self) -> Result<()> {
        if self.pending {
            Err(Interrupted)
        } else {
            Ok(())
        }
    }
    fn body(&self, f: Function) -> Result<&Body> {
        self.clean()?;
        if f.root != self.root {
            return Err(Foreign);
        }
        self.fs.get(f.i).filter(|b| b.id == f).ok_or(Dead)
    }
    fn global(&self, g: Global) -> Result<&Data> {
        self.clean()?;
        if g.root != self.root {
            return Err(Foreign);
        }
        self.gs.get(g.i).ok_or(Dead)
    }
    // Private operation effects. No user closures or Drop guard in the commit window.
    fn publish<T>(
        &mut self,
        f: Function,
        cfg: bool,
        op: impl FnOnce(&mut Body, u64) -> Result<T>,
    ) -> Result<T> {
        self.body(f)?;
        let t = inc(self.clock)?;
        self.pending = true;
        let b = self.fs.get_mut(f.i).ok_or(Dead)?;
        let result = op(b, t)?;
        b.body = t;
        if cfg {
            b.cfg = t;
        }
        self.clock = t;
        self.pending = false;
        Ok(result)
    }
    fn update(&mut self, g: Global, value: i64) -> Result<()> {
        if self.global(g)?.value == value {
            return Ok(());
        }
        let t = inc(self.clock)?;
        *self.gs.get_mut(g.i).ok_or(Dead)? = Data { value, version: t };
        self.clock = t;
        Ok(())
    }
}
// Construction loans can be forgotten. The graph, not the loan, owns the open exit.
pub struct Session(Graph);
pub struct Verified(Graph);
pub struct Block<'a> {
    g: &'a mut Graph,
    f: Function,
}
#[derive(Clone, Copy)]
pub struct View<'a>(&'a Graph);
pub struct Local<'a> {
    g: &'a mut Graph,
    f: Function,
}
pub struct Editor<'a> {
    g: &'a mut Graph,
    f: Function,
}
impl Session {
    pub fn new() -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let root = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
            .map_err(|_| Storage)?;
        Ok(Self(Graph {
            root,
            clock: 0,
            pending: false,
            fs: Vec::new(),
            gs: Vec::new(),
            table: Vec::new(),
        }))
    }
    pub fn global(&mut self, value: i64) -> Result<Global> {
        self.0.clean()?;
        let t = inc(self.0.clock)?;
        let id = Global {
            root: self.0.root,
            i: self.0.gs.len(),
        };
        push(&mut self.0.gs, Data { value, version: t })?;
        self.0.clock = t;
        Ok(id)
    }
    pub fn function(&mut self) -> Result<Function> {
        self.0.clean()?;
        let t = inc(self.0.clock)?;
        let id = Function {
            root: self.0.root,
            i: self.0.fs.len(),
        };
        let mut b = Body {
            id,
            nodes: Vec::new(),
            pins: Vec::new(),
            exit: Exit::Open,
            body: t,
            cfg: t,
        };
        b.insert(Op::Arg, t)?;
        push(&mut self.0.fs, b)?;
        self.0.clock = t;
        Ok(id)
    }
    pub fn view(&self) -> View<'_> {
        View(&self.0)
    }
    pub fn resume(&mut self, f: Function) -> Result<Block<'_>> {
        if !matches!(self.0.body(f)?.exit, Exit::Open) {
            return Err(Sealed);
        }
        Ok(Block { g: &mut self.0, f })
    }
    pub fn scoped<T>(
        &mut self,
        f: Function,
        work: impl FnOnce(Block<'_>) -> Result<T>,
    ) -> Result<T> {
        work(self.resume(f)?)
    }
    pub fn edit(&mut self, f: Function) -> Result<Editor<'_>> {
        editor(&mut self.0, f)
    }
    pub fn verify(self) -> Result<Verified> {
        audit(&self.0)?;
        Ok(Verified(self.0))
    }
}
impl Block<'_> {
    pub fn param(&self) -> Int {
        Int { f: self.f, i: 0 }
    }
    fn emit(&mut self, op: Op) -> Result<Int> {
        self.g.publish(self.f, false, |b, t| b.insert(op, t))
    }
    pub fn literal(&mut self, x: i64) -> Result<Int> {
        self.emit(Op::Literal(x))
    }
    pub fn load(&mut self, g: Global) -> Result<Int> {
        self.g.global(g)?;
        self.emit(Op::Load(g))
    }
    pub fn call(&mut self, f: Function, x: Int) -> Result<Int> {
        self.g.body(f)?;
        self.g.body(self.f)?.get(x)?;
        self.emit(Op::Call(f, x))
    }
    pub fn int_add(&mut self, a: Int, b: Int) -> Result<Int> {
        let f = self.g.body(self.f)?;
        match (f.op(a)?, f.op(b)?) {
            // LLVM plain i64 addition is modulo 2^64. No host identity uses wrapping arithmetic.
            (Op::Literal(x), Op::Literal(y)) => self.literal(x.wrapping_add(y)),
            _ => self.emit(Op::Add(a, b)),
        }
    }
    pub fn ret(self, v: Int) -> Result<()> {
        self.g.body(self.f)?.get(v)?;
        self.g.publish(self.f, true, |b, _| {
            b.exit = Exit::Ret(v);
            b.register(v, Use::Return)
        })
    }
    pub fn branch_twice(self, v: Int) -> Result<()> {
        self.g.body(self.f)?.get(v)?;
        self.g.publish(self.f, true, |b, _| {
            b.exit = Exit::Join(v);
            b.register(v, Use::First)?;
            b.register(v, Use::Second)
        })
    }
}
fn editor(g: &mut Graph, f: Function) -> Result<Editor<'_>> {
    if matches!(g.body(f)?.exit, Exit::Open) {
        return Err(Incomplete);
    }
    Ok(Editor { g, f })
}
impl View<'_> {
    pub fn left(self, site: Int) -> Result<Left> {
        let b = self.0.body(site.f)?;
        if !matches!(b.op(site)?, Op::Add(..)) {
            return Err(Role);
        }
        Ok(Left {
            site,
            stamp: b.get(site)?.left_stamp,
        })
    }
    pub fn uses(self, v: Int) -> Result<usize> {
        Ok(self.0.body(v.f)?.get(v)?.uses.len())
    }
    pub fn shape(self, f: Function) -> Result<Shape> {
        Ok(match self.0.body(f)?.exit {
            Exit::Open => Shape::Prefix,
            Exit::Ret(_) => Shape::Straight,
            Exit::Join(_) => Shape::RepeatedJoin,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Prefix,
    Straight,
    RepeatedJoin,
}
impl Editor<'_> {
    pub fn function(&self) -> Function {
        self.f
    }
    pub fn view(&self) -> View<'_> {
        View(self.g)
    }
    pub fn local(&mut self) -> Local<'_> {
        Local {
            g: self.g,
            f: self.f,
        }
    }
    pub fn simplify_cfg(&mut self) -> Result<()> {
        let Exit::Join(v) = self.g.body(self.f)?.exit else {
            return Ok(());
        };
        if !self.g.body(self.f)?.pins.is_empty() {
            return Err(AddressTaken);
        }
        self.g.publish(self.f, true, |b, _| {
            b.remove(v, Use::First)?;
            b.remove(v, Use::Second)?;
            b.exit = Exit::Ret(v);
            b.register(v, Use::Return)
        })
    }
}
impl Local<'_> {
    pub fn replace_left(&mut self, target: Left, new: Int) -> Result<()> {
        let b = self.g.body(self.f)?;
        let site = target.site;
        if b.get(site)?.left_stamp != target.stamp {
            return Err(Stale);
        }
        let Op::Add(old, _) = b.op(site)? else {
            return Err(Role);
        };
        b.get(new)?;
        if new.i >= site.i {
            return Err(Unavailable);
        }
        if old == new {
            return Ok(());
        }
        self.g.publish(self.f, false, |b, t| {
            b.route(old, Use::Left(site.i), new, t)
        })
    }
    pub fn simplify(&mut self) -> Result<()> {
        let len = self.g.body(self.f)?.nodes.len();
        for i in 0..len {
            let b = self.g.body(self.f)?;
            let Some(Op::Add(x, y)) = b.nodes.get(i).ok_or(Invariant)?.op else {
                continue;
            };
            if !matches!(b.op(y)?, Op::Literal(0)) {
                continue;
            }
            let old = b.handle(i);
            self.g.publish(self.f, false, |b, t| {
                while let Some(r) = b.get(old)?.uses.last().copied() {
                    b.route(old, r, x, t)?;
                }
                b.retire(old)
            })?;
        }
        Ok(())
    }
    pub fn dce(&mut self) -> Result<()> {
        let len = self.g.body(self.f)?.nodes.len();
        for i in (0..len).rev() {
            let b = self.g.body(self.f)?;
            let n = b.nodes.get(i).ok_or(Invariant)?;
            if matches!(n.op, Some(Op::Add(..))) && n.uses.is_empty() {
                let id = b.handle(i);
                self.g.publish(self.f, false, |b, _| b.retire(id))?;
            }
        }
        Ok(())
    }
}
pub type Pass = fn(&mut Editor<'_>) -> Result<()>;
pub type Dynamic<'a> = dyn FnMut(&mut Editor<'_>) -> Result<()> + 'a;
/// Exact address initializer occurrence. Distinct from a global's integer value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelSlot {
    root: u64,
    index: usize,
}
impl Verified {
    pub fn export_join(&mut self, f: Function) -> Result<LabelSlot> {
        let g = &mut self.0;
        if !matches!(g.body(f)?.exit, Exit::Join(_)) {
            return Err(Role);
        }
        let t = inc(g.clock)?;
        let index = g.table.len();
        g.table.try_reserve(1).map_err(|_| Storage)?;
        let b = g.fs.get_mut(f.i).ok_or(Dead)?;
        b.pins.try_reserve(1).map_err(|_| Storage)?;
        g.pending = true;
        g.table.push(f);
        b.pins.push(index);
        g.clock = t;
        g.pending = false;
        Ok(LabelSlot {
            root: g.root,
            index,
        })
    }
    pub fn retarget(&mut self, slot: LabelSlot, to: Function) -> Result<()> {
        let g = &mut self.0;
        g.clean()?;
        if slot.root != g.root {
            return Err(Foreign);
        }
        if !matches!(g.body(to)?.exit, Exit::Join(_)) {
            return Err(Role);
        }
        let from = *g.table.get(slot.index).ok_or(Dead)?;
        if from == to {
            return Ok(());
        }
        let j = g
            .body(from)?
            .pins
            .iter()
            .position(|&i| i == slot.index)
            .ok_or(Invariant)?;
        let t = inc(g.clock)?;
        g.fs.get_mut(to.i)
            .ok_or(Dead)?
            .pins
            .try_reserve(1)
            .map_err(|_| Storage)?;
        g.pending = true;
        // j is from this same list. Only a distinct destination has been reserved.
        g.fs.get_mut(from.i).ok_or(Dead)?.pins.remove(j);
        g.fs.get_mut(to.i).ok_or(Dead)?.pins.push(slot.index);
        *g.table.get_mut(slot.index).ok_or(Dead)? = to;
        g.clock = t;
        g.pending = false;
        Ok(())
    }
    pub fn view(&self) -> View<'_> {
        View(&self.0)
    }
    pub fn audit(&self) -> Result<()> {
        audit(&self.0)
    }
    pub fn edit(&mut self, f: Function) -> Result<Editor<'_>> {
        editor(&mut self.0, f)
    }
    pub fn set_initializer(&mut self, g: Global, x: i64) -> Result<()> {
        self.0.update(g, x)
    }
    pub fn each(&mut self, mut pass: impl FnMut(&mut Editor<'_>) -> Result<()>) -> Result<()> {
        self.0.clean()?;
        for i in 0..self.0.fs.len() {
            let f = Function {
                root: self.0.root,
                i,
            };
            pass(&mut self.edit(f)?)?;
            self.0.clean()?;
        }
        Ok(())
    }
    pub fn run<A, B, C>(&mut self, (mut a, mut b, mut c): (A, B, C)) -> Result<()>
    where
        A: FnMut(&mut Editor<'_>) -> Result<()>,
        B: FnMut(&mut Editor<'_>) -> Result<()>,
        C: FnMut(&mut Editor<'_>) -> Result<()>,
    {
        self.each(|e| {
            a(e)?;
            b(e)?;
            c(e)
        })
    }
    pub fn dynamic(&mut self, ps: &mut [&mut Dynamic<'_>]) -> Result<()> {
        self.each(|e| {
            for p in &mut *ps {
                p(e)?;
            }
            Ok(())
        })
    }
}
#[derive(Clone, Copy)]
enum Scope {
    Body(Function),
    Edges(Function),
    Init(Global),
    Everything,
}
impl Scope {
    fn version(self, g: &Graph) -> Result<u64> {
        g.clean()?;
        Ok(match self {
            Self::Body(f) => g.body(f)?.body,
            Self::Edges(f) => g.body(f)?.cfg,
            Self::Init(h) => g.global(h)?.version,
            Self::Everything => g.clock,
        })
    }
}
pub struct Reads<'a> {
    g: &'a Graph,
    deps: Vec<(Scope, u64)>,
    failed: bool,
}
impl Reads<'_> {
    fn read(&mut self, s: Scope) -> Result<()> {
        // Latch failures. A custom query may catch an error or take a negative branch.
        let r = s.version(self.g).and_then(|v| push(&mut self.deps, (s, v)));
        if r.is_err() {
            self.failed = true;
        }
        r
    }
    pub fn shape(&mut self, f: Function) -> Result<Shape> {
        self.read(Scope::Edges(f))?;
        View(self.g).shape(f)
    }
    pub fn initializer(&mut self, g: Global) -> Result<i64> {
        self.read(Scope::Init(g))?;
        Ok(self.g.global(g)?.value)
    }
    pub fn first_load(&mut self, f: Function) -> Result<Option<Global>> {
        self.read(Scope::Body(f))?;
        Ok(self.g.body(f)?.nodes.iter().find_map(|n| match n.op {
            Some(Op::Load(g)) => Some(g),
            _ => None,
        }))
    }
    pub fn callee(&mut self, f: Function) -> Result<Option<Function>> {
        self.read(Scope::Body(f))?;
        Ok(self.g.body(f)?.nodes.iter().find_map(|n| match n.op {
            Some(Op::Call(g, _)) => Some(g),
            _ => None,
        }))
    }
    pub fn observe(&mut self) -> Result<View<'_>> {
        self.read(Scope::Everything)?;
        Ok(View(self.g))
    }
}
type Compute<T> = fn(&mut Reads<'_>, Function) -> Result<T>;
struct Entry<T> {
    f: Function,
    reads: Vec<(Scope, u64)>,
    result: T,
}
pub struct Query<T> {
    read: Compute<T>,
    saved: Option<Entry<T>>,
    runs: u64,
}
impl<T: Copy> Query<T> {
    pub fn new(read: Compute<T>) -> Self {
        Self {
            read,
            saved: None,
            runs: 0,
        }
    }
    pub fn computations(&self) -> u64 {
        self.runs
    }
    pub fn get(&mut self, view: View<'_>, f: Function) -> Result<T> {
        let g = view.0;
        g.body(f)?;
        if let Some(e) = &self.saved
            && f == e.f
        {
            let mut current = true;
            for &(s, v) in &e.reads {
                if s.version(g)? != v {
                    current = false;
                    break;
                }
            }
            if current {
                return Ok(e.result);
            }
        }
        let mut q = Reads {
            g,
            deps: Vec::new(),
            failed: false,
        };
        let result = (self.read)(&mut q, f)?;
        self.runs = inc(self.runs)?;
        self.saved = if q.failed {
            None
        } else {
            Some(Entry {
                f,
                reads: q.deps,
                result,
            })
        };
        Ok(result)
    }
}
// Independent audit, deriving occurrences separately from mutation code.
fn audit(g: &Graph) -> Result<()> {
    g.clean()?;
    for (slot, &f) in g.table.iter().enumerate() {
        let b = g.body(f)?;
        if !matches!(b.exit, Exit::Join(_)) || b.pins.iter().filter(|&&id| id == slot).count() != 1
        {
            return Err(Invariant);
        }
    }
    for (i, b) in g.fs.iter().enumerate() {
        for &slot in &b.pins {
            if g.table.get(slot) != Some(&b.id) {
                return Err(Invariant);
            }
        }
        if b.id != (Function { root: g.root, i }) || !matches!(b.op(b.handle(0))?, Op::Arg) {
            return Err(Invariant);
        }
        let mut want = Vec::new();
        for _ in &b.nodes {
            push(&mut want, Vec::new())?;
        }
        let mut record = |v: Int, r: Use, limit: usize| -> Result<()> {
            b.get(v)?;
            if v.i >= limit {
                return Err(Unavailable);
            }
            push(want.get_mut(v.i).ok_or(Invariant)?, r)
        };
        for (j, n) in b.nodes.iter().enumerate() {
            match n.op {
                Some(Op::Add(a, c)) => {
                    record(a, Use::Left(j), j)?;
                    record(c, Use::Right(j), j)?;
                }
                Some(Op::Call(f, x)) => {
                    g.body(f)?;
                    record(x, Use::Argument(j), j)?;
                }
                Some(Op::Load(h)) => {
                    g.global(h)?;
                }
                Some(Op::Arg) if j != 0 => return Err(Invariant),
                _ => (),
            }
        }
        let m = b.nodes.len();
        match b.exit {
            Exit::Open => return Err(Incomplete),
            Exit::Ret(x) => record(x, Use::Return, m)?,
            Exit::Join(x) => {
                record(x, Use::First, m)?;
                record(x, Use::Second, m)?;
            }
        }
        for (w, n) in want.iter().zip(&b.nodes) {
            if w.len() != n.uses.len() || !w.iter().all(|role| n.uses.contains(role)) {
                return Err(Invariant);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
extern crate self as editlab;
#[cfg(test)]
mod consumer;
#[cfg(test)]
mod oracle;
