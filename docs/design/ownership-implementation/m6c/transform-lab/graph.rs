//! Isolated, closed, scalar benchmark grammar. See CONTRACT.md for all guard proofs.
#![forbid(unsafe_code)]
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(wide))]
type K = u32;
#[cfg(wide)]
type K = usize;
type Brand<'s> = PhantomData<fn(&'s ()) -> &'s ()>;
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Storage,
    Owner,
    Dead,
    Role,
    Unavailable,
    Interrupted,
    Invalid,
}
pub type Result<T> = std::result::Result<T, Error>;
use Error::*;
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Nil,
    Arg,
    Const,
    Flag,
    Callee,
    Label,
    Side,
    Add,
    Sub,
    Call,
    Cond,
    Phi,
    Ret,
    Free,
}
use Op::*;
impl Op {
    fn arity(self) -> usize {
        match self {
            Add | Sub | Call | Cond | Phi => 2,
            Ret | Side => 1,
            _ => 0,
        }
    }
    fn pure(self) -> bool {
        matches!(self, Add | Sub)
    }
}
#[derive(Clone, Copy, Default)]
struct Link {
    def: K,
    prior: K,
    after: K,
}
#[derive(Clone, Copy)]
struct Row {
    input: [Link; 2],
    head: K,
    prev: K,
    next: K,
    serial: K,
    info: K,
    op: Op,
    name: u8,
    annotation: bool,
}
impl Row {
    fn bare(op: Op) -> Self {
        Self {
            input: [Link::default(); 2],
            head: 0,
            prev: 0,
            next: 0,
            serial: 1,
            info: 0,
            op,
            name: 0,
            annotation: false,
        }
    }
}
#[cfg(not(tiny))]
const PAGE: usize = 256;
#[cfg(tiny)]
const PAGE: usize = 32;
#[derive(Default)]
struct Pool {
    #[cfg(not(any(flat, fixed)))]
    pages: Vec<Vec<Row>>,
    #[cfg(fixed)]
    pages: Vec<Box<[Row; PAGE]>>,
    #[cfg(flat)]
    rows: Vec<Row>,
    len: usize,
}
impl Pool {
    #[inline(always)]
    fn at(&self, k: K) -> &Row {
        let i = k as usize;
        #[cfg(flat)]
        {
            &self.rows[i]
        }
        #[cfg(not(flat))]
        {
            &self.pages[i / PAGE][i % PAGE]
        }
    }
    #[inline(always)]
    fn edit(&mut self, k: K) -> &mut Row {
        let i = k as usize;
        #[cfg(flat)]
        {
            &mut self.rows[i]
        }
        #[cfg(not(flat))]
        {
            &mut self.pages[i / PAGE][i % PAGE]
        }
    }
    fn reuse_slot(&mut self, free: &mut K, mut row: Row) -> Result<K> {
        let reuse = *free;
        if reuse != 0 {
            let old = self.at(reuse);
            row.serial = old.serial.checked_add(1).ok_or(Storage)?;
            *free = old.next;
            *self.edit(reuse) = row;
            return Ok(reuse);
        }
        self.new_slot(row)
    }
    fn new_slot(&mut self, row: Row) -> Result<K> {
        let i = self.len;
        if i >= (K::MAX as usize) / 2 {
            return Err(Storage);
        }
        #[cfg(flat)]
        {
            self.rows.try_reserve(1).map_err(|_| Storage)?;
            self.rows.push(row)
        }
        #[cfg(not(flat))]
        {
            if i % PAGE == 0 {
                self.pages.try_reserve(1).map_err(|_| Storage)?;
                let mut page = Vec::new();
                page.try_reserve_exact(PAGE).map_err(|_| Storage)?;
                #[cfg(fixed)]
                {
                    page.resize(PAGE, Row::bare(Nil));
                    let block = page.into_boxed_slice().try_into().map_err(|_| Invalid)?;
                    self.pages.push(block)
                }
                #[cfg(not(fixed))]
                self.pages.push(page)
            }
            #[cfg(fixed)]
            {
                self.pages[i / PAGE][i % PAGE] = row;
            }
            #[cfg(not(fixed))]
            self.pages[i / PAGE].push(row)
        }
        self.len += 1;
        Ok(i as K)
    }
    fn free_row(&mut self, k: K, free: &mut K) {
        let prior = *free;
        let v = self.edit(k);
        v.op = Free;
        v.next = prior;
        if v.serial != K::MAX {
            *free = k
        }
    }
    #[inline(always)]
    fn link(&mut self, pos: K) -> &mut Link {
        &mut self.edit(pos / 2).input[(pos % 2) as usize]
    }
    #[inline]
    fn attach(&mut self, pos: K, def: K) {
        let after = self.at(def).head;
        *self.link(pos) = Link {
            def,
            prior: 0,
            after,
        };
        self.edit(def).head = pos;
        if after != 0 {
            self.link(after).prior = pos
        }
    }
    #[inline]
    fn detach(&mut self, pos: K) {
        let e = *self.link(pos);
        if e.prior == 0 {
            self.edit(e.def).head = e.after
        } else {
            self.link(e.prior).after = e.after
        }
        if e.after != 0 {
            self.link(e.after).prior = e.prior
        }
    }
    fn put(&mut self, row: Row, a: K, b: K) -> Result<K> {
        let arity = row.op.arity();
        let i = self.new_slot(row)?;
        if arity > 0 {
            self.attach(i * 2, a)
        }
        if arity > 1 {
            self.attach(i * 2 + 1, b)
        }
        Ok(i)
    }
    #[inline]
    fn drop_inputs(&mut self, k: K) {
        let arity = self.at(k).op.arity();
        if arity > 0 {
            self.detach(2 * k)
        }
        if arity > 1 {
            self.detach(2 * k + 1)
        }
    }
    fn rauw(&mut self, from: K, to: K) {
        // All roles in the admitted scalar grammar accept the same i64.
        // The chosen definition precedes the source. It cannot be the source.
        #[cfg(splice)]
        {
            let mut key = self.at(from).head;
            if key == 0 {
                return;
            }
            let mut old = self.at(to).head;
            if old != 0 {
                self.link(old).prior = key
            }
            while key != 0 {
                let e = self.link(key);
                let next = e.after;
                *e = Link {
                    def: to,
                    prior: next,
                    after: old,
                };
                old = key;
                key = next;
            }
            self.edit(from).head = 0;
            self.edit(to).head = old;
        }
        #[cfg(not(splice))]
        loop {
            let head = self.at(from).head;
            if head == 0 {
                break;
            }
            self.detach(head);
            self.attach(head, to);
        }
    }
}
#[derive(Default)]
struct Body {
    x: K,
    y: K,
    first: K,
    last: K,
    start: K,
    limit: K,
    branch: K,
    sparse: bool,
    free: K,
    removed: usize,
    facts: Option<Facts>,
}
impl Body {
    fn append(&mut self, p: &mut Pool, op: Op, a: K, b: K, name: u8) -> Result<K> {
        let mut row = Row::bare(op);
        row.prev = self.last;
        row.name = name;
        row.annotation = op == Call;
        let key = p.put(row, a, b)?;
        if self.last != 0 {
            p.edit(self.last).next = key
        } else {
            self.first = key
        }
        self.last = key;
        Ok(key)
    }
    fn unlink(&mut self, p: &mut Pool, k: K) {
        let prev = p.at(k).prev;
        let next = p.at(k).next;
        if prev != 0 {
            p.edit(prev).next = next
        } else {
            self.first = next
        }
        if next != 0 {
            p.edit(next).prev = prev
        } else {
            self.last = prev
        }
        p.drop_inputs(k);
        if let Some(q) = &mut self.facts
            && q.valid
        {
            // A clean query has one cell per live binary operation.
            if p.at(k).op.pure() {
                q.active -= 1;
            }
        }
        p.free_row(k, &mut self.free);
        if !self.sparse {
            self.removed += 1;
            if self.removed > ((self.limit - self.start) as usize) / 2 {
                self.sparse = true
            }
        }
    }
}
struct Facts {
    cells: Vec<u8>,
    active: usize,
    valid: bool,
    scans: usize,
}
impl Facts {
    fn mask(&self, b: &Body, p: &Pool, d: K) -> u8 {
        if d == b.x {
            1
        } else if d == b.y {
            2
        } else if p.at(d).op == Const {
            0
        } else {
            self.cells[(d - b.start) as usize]
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntId {
    root: u64,
    f: usize,
    k: K,
    serial: K,
}
pub struct Module {
    root: u64,
    pool: Pool,
    bodies: Vec<Body>,
    pending: bool,
    zero: K,
    two: K,
    three: K,
    five: K,
    one: K,
    echo: K,
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Many,
    Join,
    Mixed,
    Chain,
    Cold,
    Calls,
    Fan,
    Flow,
}
use Shape::*;
pub struct Input(Module);
impl Input {
    pub fn verify(self) -> Result<Module> {
        self.0.audit()?;
        Ok(self.0)
    }
}
impl Module {
    // This fixture uses NoFolder inputs on both hosts, equivalent to pre-existing IR.
    pub fn fixture(s: Shape, n: usize) -> Result<Input> {
        if n == 0 {
            return Err(Invalid);
        }
        static IDS: AtomicU64 = AtomicU64::new(1);
        let root = IDS
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
            .map_err(|_| Storage)?;
        let mut pool = Pool::default();
        pool.new_slot(Row::bare(Nil))?;
        let mut constant = |v: K| {
            let mut r = Row::bare(Const);
            r.info = v;
            pool.new_slot(r)
        };
        let zero = constant(0)?;
        let two = constant(2)?;
        let three = constant(3)?;
        let one = pool.new_slot(Row::bare(Flag))?;
        let echo = if matches!(s, Calls | Mixed) {
            pool.new_slot(Row::bare(Callee))?
        } else {
            0
        };
        let mut m = Self {
            root,
            pool,
            bodies: Vec::new(),
            pending: false,
            zero,
            two,
            three,
            one,
            echo,
            five: 0,
        };
        let count = if matches!(s, Many | Mixed | Join) {
            n
        } else {
            1
        };
        for i in 0..count {
            let kind = if s == Mixed {
                [Many, Join, Calls, Chain][i % 4]
            } else {
                s
            };
            m.build(kind, if s == Mixed { 4 } else { n })?;
        }
        Ok(Input(m))
    }
    fn build(&mut self, kind: Shape, n: usize) -> Result<()> {
        self.bodies.try_reserve(1).map_err(|_| Storage)?;
        let p = &mut self.pool;
        let x = p.new_slot(Row::bare(Arg))?;
        let y = p.new_slot(Row::bare(Arg))?;
        let mut b = Body {
            x,
            y,
            start: y + 1,
            ..Body::default()
        };
        let mut v = x;
        match kind {
            Many => {
                v = b.append(p, Add, self.two, self.three, 1)?;
                for j in 0..3 {
                    b.append(p, Sub, v, x, 2 + 2 * j)?;
                    v = b.append(
                        p,
                        Add,
                        v,
                        if j == 0 || cfg!(xonly) { x } else { y },
                        3 + 2 * j,
                    )?;
                }
            }
            Join => {
                let a = b.append(p, Add, x, self.zero, 0)?;
                v = b.append(p, Add, a, y, 0)?;
                b.append(p, Sub, a, x, 0)?;
                let label = p.new_slot(Row::bare(Label))?;
                let side = p.put(Row::bare(Side), self.one, 0)?;
                b.branch = b.append(p, Cond, label, label, 0)?;
                p.edit(b.branch).info = side;
                v = b.append(p, Phi, v, v, 0)?;
            }
            Fan => {
                let a = b.append(p, Add, x, self.zero, 0)?;
                v = y;
                for _ in 0..n {
                    v = b.append(p, Add, a, v, 0)?
                }
            }
            Chain | Flow | Cold | Calls => {
                for _ in 0..n {
                    if kind == Cold {
                        v = b.append(p, Add, v, y, 0)?
                    } else {
                        let a = b.append(p, Add, v, self.zero, 0)?;
                        if kind == Calls {
                            v = b.append(p, Call, a, self.echo, 0)?
                        } else {
                            b.append(p, Sub, a, x, 0)?;
                            v = b.append(p, Add, a, y, 0)?
                        }
                    }
                }
            }
            Mixed => return Err(Invalid),
        }
        b.append(p, Ret, v, 0, 0)?;
        b.limit = p.len as K;
        self.bodies.push(b);
        Ok(())
    }
    fn clean(&self) -> Result<()> {
        if self.pending {
            Err(Interrupted)
        } else {
            Ok(())
        }
    }
    pub fn run(&mut self, mut pass: impl FnMut(&mut Editor<'_>) -> Result<()>) -> Result<()> {
        self.clean()?;
        for (i, b) in self.bodies.iter_mut().enumerate() {
            let mut e = Editor {
                pool: &mut self.pool,
                body: b,
                root: self.root,
                f: i,
                pending: &mut self.pending,
                #[cfg(key)]
                zero: self.zero,
                two: self.two,
                three: self.three,
                five: &mut self.five,
                scan: Scan::default(),
                tag: PhantomData,
            };
            e.rewind();
            pass(&mut e)?;
            if self.pending {
                return Err(Interrupted);
            }
        }
        Ok(())
    }
    pub fn live(&self, id: IntId) -> Result<()> {
        self.clean()?;
        if id.root != self.root {
            return Err(Owner);
        }
        let r = self.pool.at(id.k);
        if r.op == Free || id.serial != r.serial {
            return Err(Dead);
        }
        Ok(())
    }
}
#[derive(Default)]
struct Scan {
    cursor: K,
    stop: K,
    dense: bool,
}
pub struct Editor<'g> {
    pool: &'g mut Pool,
    body: &'g mut Body,
    root: u64,
    f: usize,
    pending: &'g mut bool,
    #[cfg(key)]
    zero: K,
    two: K,
    three: K,
    five: &'g mut K,
    scan: Scan,
    tag: Brand<'g>,
}
pub struct AddEdit<'s, 'g> {
    ed: &'s mut Editor<'g>,
    k: K,
    step: Brand<'s>,
}
pub struct Unused<'s, 'g> {
    ed: &'s mut Editor<'g>,
    k: K,
}
#[derive(Clone, Copy)]
pub struct Operand<'s, 'g> {
    key: K,
    immediate: Option<K>,
    step: Brand<'s>,
    epoch: Brand<'g>,
}
impl Operand<'_, '_> {
    pub fn is_zero(self) -> bool {
        self.immediate == Some(0)
    }
    pub fn constant(self) -> Option<u64> {
        self.immediate.map(|x| x as u64)
    }
}
impl<'g> Editor<'g> {
    fn pair<'s>(&self, site: K, step: Brand<'s>) -> (Operand<'s, 'g>, Operand<'s, 'g>) {
        let p = &self.pool;
        let [a, b] = p.at(site).input;
        let capture = |k| {
            #[cfg(not(key))]
            let v = p.at(k);
            Operand {
                key: k,
                #[cfg(not(key))]
                immediate: (v.op == Const).then_some(v.info),
                // The verified universe in this control has just four i64 constants.
                #[cfg(key)]
                immediate: if k == self.zero {
                    Some(0)
                } else if k == self.two {
                    Some(2)
                } else if k == self.three {
                    Some(3)
                } else if k == *self.five {
                    Some(5)
                } else {
                    None
                },
                step,
                epoch: PhantomData,
            }
        };
        (capture(a.def), capture(b.def))
    }
    pub fn rewind(&mut self) {
        let b = &self.body;
        let dense = !cfg!(linked) && !b.sparse;
        self.scan = Scan {
            cursor: if dense { b.start } else { b.first },
            stop: if dense { b.limit } else { 0 },
            dense,
        }
    }
    fn next(&mut self) -> Option<K> {
        if self.scan.cursor == self.scan.stop {
            return None;
        }
        let k = self.scan.cursor;
        self.scan.cursor = if self.scan.dense {
            k + 1
        } else {
            self.pool.at(k).next
        };
        Some(k)
    }
    pub fn next_add<'s>(&'s mut self) -> Option<AddEdit<'s, 'g>> {
        while let Some(k) = self.next() {
            if self.pool.at(k).op == Add {
                return Some(AddEdit {
                    ed: self,
                    k,
                    step: PhantomData,
                });
            }
        }
        None
    }
    // The reverse traversal visits each predecessor after all later ordinary users.
    pub fn dead_code(&mut self) {
        if cfg!(reverse) && !self.body.sparse {
            for k in (self.body.start..self.body.limit).rev() {
                let r = self.pool.at(k);
                if r.op.pure() && r.head == 0 {
                    self.erase_unused(k)
                }
            }
            self.rewind();
            return;
        }
        let mut k = self.body.last;
        while k != 0 {
            let r = self.pool.at(k);
            let prev = r.prev;
            if r.op.pure() && r.head == 0 {
                self.erase_unused(k)
            }
            k = prev;
        }
        self.rewind()
    }
    pub fn next_unused<'s>(&'s mut self) -> Option<Unused<'s, 'g>> {
        while let Some(k) = self.next() {
            let r = self.pool.at(k);
            if r.op.pure() && r.head == 0 {
                return Some(Unused { ed: self, k });
            }
        }
        None
    }
    fn erase_unused(&mut self, k: K) {
        *self.pending = true;
        self.body.unlink(self.pool, k);
        *self.pending = false
    }
    fn replace(&mut self, k: K, to: K) {
        *self.pending = true;
        if let Some(q) = &self.body.facts
            && q.valid
        {
            let keep = !cfg!(invalidate)
                && q.mask(self.body, self.pool, k) == q.mask(self.body, self.pool, to);
            if !keep {
                self.invalidate()
            }
        }
        self.pool.rauw(k, to);
        self.body.unlink(self.pool, k);
        *self.pending = false;
    }
    fn invalidate(&mut self) {
        if let Some(q) = &mut self.body.facts {
            q.valid = false;
        }
    }
    fn id(&self, k: K) -> IntId {
        IntId {
            root: self.root,
            f: self.f,
            k,
            serial: self.pool.at(k).serial,
        }
    }
    fn admit(&self, id: IntId) -> Result<K> {
        if self.root != id.root || self.f != id.f {
            return Err(Owner);
        }
        let v = self.pool.at(id.k);
        if id.serial != v.serial || v.op == Free {
            return Err(Dead);
        }
        Ok(id.k)
    }
    pub fn revisit_add<'s>(&'s mut self, id: IntId) -> Result<AddEdit<'s, 'g>> {
        let k = self.admit(id)?;
        if self.pool.at(k).op != Add {
            return Err(Role);
        }
        // Random worklist visits define a new scan boundary.
        self.scan = Scan::default();
        Ok(AddEdit {
            ed: self,
            k,
            step: PhantomData,
        })
    }
    pub fn simplify_cfg(&mut self) -> bool {
        let b = &mut self.body;
        let c = b.branch;
        if c == 0 {
            return false;
        }
        // The grammar only admits one repeated edge with identical incomings,
        // a sole PHI and return, and no external address or exceptional edges.
        *self.pending = true;
        let p = &mut self.pool;
        let side = p.at(c).info;
        let label = p.at(c).input[0].def;
        let phi = p.at(c).next;
        let x = p.at(phi).input[0].def;
        p.rauw(phi, x);
        b.unlink(p, phi);
        b.unlink(p, c);
        p.drop_inputs(side);
        p.free_row(side, &mut b.free);
        p.free_row(label, &mut b.free);
        b.branch = 0;
        *self.pending = false;
        self.rewind();
        true
    }
    pub fn analyze(&mut self) -> Result<usize> {
        let b = &mut self.body;
        if let Some(q) = &b.facts
            && q.valid
        {
            return Ok(q.active);
        }
        let mut q = b.facts.take().unwrap_or(Facts {
            active: 2,
            scans: 0,
            valid: false,
            cells: Vec::new(),
        });
        // Scans are diagnostic only. Failure to allocate is explicit and leaves no cache.
        q.scans = q.scans.saturating_add(1);
        q.active = 2;
        let mut k = b.first;
        while k != 0 {
            let row = self.pool.at(k);
            if matches!(row.op, Add | Sub | Call | Phi) {
                let a = q.mask(b, self.pool, row.input[0].def);
                let rhs = if row.op == Call {
                    0
                } else {
                    q.mask(b, self.pool, row.input[1].def)
                };
                let i = (k - b.start) as usize;
                if i >= q.cells.len() {
                    let more = i + 1 - q.cells.len();
                    q.cells.try_reserve(more).map_err(|_| Storage)?;
                    q.cells.resize(i + 1, 0)
                }
                q.cells[i] = a | rhs;
                if row.op.pure() {
                    q.active += 1
                }
            }
            k = row.next;
        }
        q.valid = true;
        let result = q.active;
        b.facts = Some(q);
        Ok(result)
    }
    pub fn forget_analysis(&mut self) {
        self.invalidate()
    }
    pub fn analyze_count(&self) -> usize {
        self.body.facts.as_ref().map_or(0, |x| x.scans)
    }
    // Closed grammar constant fold. Not a general fold hook or an implicit fallback.
    fn prepare_sum(&mut self) -> Result<K> {
        if *self.five == 0 {
            let mut r = Row::bare(Const);
            r.info = self.pool.at(self.two).info + self.pool.at(self.three).info;
            *self.five = self.pool.new_slot(r)?;
        }
        Ok(*self.five)
    }
}
impl Unused<'_, '_> {
    pub fn erase(self) {
        self.ed.erase_unused(self.k)
    }
}
impl<'s, 'g> AddEdit<'s, 'g> {
    pub fn id(&self) -> IntId {
        self.ed.id(self.k)
    }
    pub fn operands(&self) -> (Operand<'s, 'g>, Operand<'s, 'g>) {
        self.ed.pair(self.k, self.step)
    }
    pub fn replace_with(self, operand: Operand<'s, 'g>) {
        self.ed.replace(self.k, operand.key)
    }
    pub fn replace_with_left(self) {
        let x = self.ed.pool.at(self.k).input[0].def;
        self.ed.replace(self.k, x)
    }
    pub fn replace_with_id(self, id: IntId) -> Result<()> {
        let x = self.ed.admit(id)?;
        let mut k = self.ed.pool.at(self.k).prev;
        while k != 0 && k != x {
            k = self.ed.pool.at(k).prev
        }
        if k == 0 {
            return Err(Unavailable);
        }
        self.ed.replace(self.k, x);
        Ok(())
    }
    pub fn depends_on_first(&mut self) -> Result<bool> {
        self.ed.analyze()?;
        let b = &self.ed.body;
        let q = b.facts.as_ref().ok_or(Invalid)?;
        Ok(q.mask(b, self.ed.pool, self.k) & 1 != 0)
    }
    pub fn fold(self) -> Result<bool> {
        let e = self.ed;
        let [x, y] = e.pool.at(self.k).input;
        if x.def != e.two || y.def != e.three {
            return Ok(false);
        }
        let sum = e.prepare_sum()?;
        e.replace(self.k, sum);
        Ok(true)
    }
    // Explicit NoFolder insertion of an equivalent binary, before the current site.
    pub fn insert_copy(self) -> Result<IntId> {
        let e = self.ed;
        let p = &mut e.pool;
        let k = self.k;
        let [x, y] = p.at(k).input;
        let prev = p.at(k).prev;
        let mut row = Row::bare(Add);
        row.prev = prev;
        row.next = k;
        let v = p.reuse_slot(&mut e.body.free, row)?;
        *e.pending = true;
        p.attach(2 * v, x.def);
        p.attach(2 * v + 1, y.def);
        if prev != 0 {
            p.edit(prev).next = v
        } else {
            e.body.first = v
        }
        p.edit(k).prev = v;
        e.body.sparse = true;
        if e.scan.dense {
            e.scan = Scan {
                cursor: p.at(k).next,
                stop: 0,
                dense: false,
            }
        }
        e.invalidate();
        *e.pending = false;
        Ok(e.id(v))
    }
}
#[path = "binary.rs"]
mod binary;
pub use binary::{BinaryEdit, BinaryKind};
#[path = "audit.rs"]
mod audit;
#[cfg(feature = "oracle")]
pub mod oracle;

// The admitted grammar gives each operation its own physical row. These are borrowed
// roles, not mutable edges or public row keys.
#[derive(Clone, Copy)]
pub struct IntRef<'a>(&'a Row);
impl IntRef<'_> {
    pub fn is_zero(self) -> bool {
        self.0.op == Const && self.0.info == 0
    }
    pub fn constant(self) -> Option<u64> {
        (self.0.op == Const).then_some(self.0.info as u64)
    }
}
#[derive(Clone, Copy)]
struct Site<'a> {
    p: &'a Pool,
    key: K,
}
impl<'a> Site<'a> {
    fn pair(self) -> (IntRef<'a>, IntRef<'a>) {
        let [x, y] = self.p.at(self.key).input;
        (IntRef(self.p.at(x.def)), IntRef(self.p.at(y.def)))
    }
}
pub struct AddRef<'a>(Site<'a>, IntId);
impl<'a> AddRef<'a> {
    pub fn operands(&self) -> (IntRef<'a>, IntRef<'a>) {
        self.0.pair()
    }
    pub fn id(&self) -> IntId {
        self.1
    }
}
pub struct CallRef<'a>(Site<'a>);
impl<'a> CallRef<'a> {
    pub fn argument(&self) -> IntRef<'a> {
        IntRef(self.0.p.at(self.0.p.at(self.0.key).input[0].def))
    }
    // The sole annotation in the generated grammar is immutable and shared.
    pub fn annotation(&self) -> &'static str {
        "step"
    }
    pub fn callee(&self) -> &'static str {
        "echo"
    }
}
pub struct PhiRef<'a>(Site<'a>);
pub struct Incoming<'a> {
    pub value: IntRef<'a>,
    pub predecessor: &'static str,
}
impl<'a> PhiRef<'a> {
    pub fn incoming(&self) -> [Incoming<'a>; 2] {
        let (x, y) = self.0.pair();
        [
            Incoming {
                value: x,
                predecessor: "entry",
            },
            Incoming {
                value: y,
                predecessor: "entry",
            },
        ]
    }
}
pub enum Instruction<'a> {
    Add(AddRef<'a>),
    Sub(IntRef<'a>, IntRef<'a>),
    Call(CallRef<'a>),
    RepeatedBranch,
    Phi(PhiRef<'a>),
    Return(IntRef<'a>),
}
impl Editor<'_> {
    pub fn instructions(&self) -> impl Iterator<Item = Instruction<'_>> {
        let mut cursor = self.body.first;
        std::iter::from_fn(move || {
            if cursor == 0 {
                return None;
            }
            let k = cursor;
            let r = self.pool.at(k);
            cursor = r.next;
            Some(k)
        })
        .filter_map(move |k| {
            let r = self.pool.at(k);
            let site = Site {
                p: self.pool,
                key: k,
            };
            Some(match r.op {
                Add => Instruction::Add(AddRef(site, self.id(k))),
                Sub => {
                    let (x, y) = site.pair();
                    Instruction::Sub(x, y)
                }
                Call => Instruction::Call(CallRef(site)),
                Cond => Instruction::RepeatedBranch,
                Phi => Instruction::Phi(PhiRef(site)),
                Ret => Instruction::Return(IntRef(self.pool.at(r.input[0].def))),
                Arg | Label | Flag | Nil | Side | Free | Const | Callee => return None,
            })
        })
    }
}
