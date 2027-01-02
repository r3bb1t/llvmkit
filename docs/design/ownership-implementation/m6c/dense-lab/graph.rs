// Compiled after the checked Table and error definitions from compact.rs.
// The probes are private. Only the test driver has access to raw coordinates.
#[cfg(wide)]
type K = usize;
#[cfg(not(wide))]
type K = u32;
fn pack(i: usize) -> Result<K> {
    K::try_from(i).map_err(|_| Storage)
}
#[derive(Default, Copy, Clone, Debug, PartialEq)]
enum Code {
    #[default]
    Arg,
    Add,
    Const,
    Ret,
    Gone,
    Slot,
    Field,
    Load,
    Store,
    Call,
    More,
}
impl Code {
    fn arity(self) -> usize {
        match self {
            Self::Arg | Self::Const | Self::Gone | Self::Slot => 0,
            Self::Add | Self::Store | Self::Call => 2,
            _ => 1,
        }
    }
}
#[derive(Copy, Clone, Default, Debug)]
struct Edge {
    def: K,
    prev: K,
    next: K,
}
#[derive(Default, Copy, Clone)]
struct Row {
    head: K,
    inputs: [Edge; 2],
    op: Code,
    #[cfg(ordered)]
    links: [K; 2],
    #[cfg(typed)]
    width: u32,
}
#[derive(Default)]
struct Cold {
    notes: HashMap<K, (String, usize)>, // debug label, source line
    vars: HashMap<u32, Id>,
}
#[derive(Default)]
struct Pool {
    data: Table<Row>,
    #[cfg(directory)]
    loc: Vec<K>,
    #[cfg(directory)]
    free: Vec<K>,
}
impl Pool {
    #[inline]
    fn len(&self) -> usize {
        #[cfg(directory)]
        {
            self.loc.len()
        }
        #[cfg(not(directory))]
        {
            self.data.len()
        }
    }
    #[inline]
    fn offset(&self, i: K) -> Result<usize> {
        #[cfg(directory)]
        {
            let p = *self.loc.get(i as usize).ok_or(Dead)?;
            if p == K::MAX {
                return Err(Dead);
            }
            Ok(p as usize)
        }
        #[cfg(not(directory))]
        {
            Ok(i as usize)
        }
    }
    #[inline]
    fn read(&self, i: K) -> Result<&Row> {
        self.data.get(self.offset(i)?)
    }
    #[inline]
    fn write(&mut self, i: K) -> Result<&mut Row> {
        self.data.at(self.offset(i)?)
    }
    #[inline]
    fn plan(&mut self) -> Result<K> {
        let i = pack(self.len())?;
        if i > K::MAX / 2 {
            return Err(Storage);
        }
        #[cfg(directory)]
        {
            self.loc.try_reserve(1).map_err(|_| Storage)?;
            if !self.free.is_empty() {
                return Ok(i);
            }
        }
        self.data.prepare()?;
        Ok(i)
    }
    #[inline]
    fn install(&mut self, i: K, row: Row) -> Result<()> {
        #[cfg(directory)]
        {
            if let Some(p) = self.free.pop() {
                *self.data.at(p as usize)? = row;
                self.loc.push(p);
                return Ok(());
            }
            self.loc.push(pack(self.data.len())?);
        }
        let _ = i;
        self.data.append(row)
    }
    fn edge(&mut self, k: K) -> Result<&mut Edge> {
        Ok(&mut self.write(k / 2)?.inputs[(k & 1) as usize])
    }
    fn attach(&mut self, k: K, d: K) -> Result<()> {
        let old = std::mem::replace(&mut self.write(d)?.head, k);
        if old != 0 {
            self.edge(old)?.prev = k
        }
        *self.edge(k)? = Edge {
            def: d,
            next: old,
            prev: 0,
        };
        Ok(())
    }
    fn detach(&mut self, k: K) -> Result<()> {
        let e = *self.edge(k)?;
        if e.next != 0 {
            self.edge(e.next)?.prev = e.prev
        }
        if e.prev != 0 {
            self.edge(e.prev)?.next = e.next
        } else {
            self.write(e.def)?.head = e.next
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Id {
    function: u64,
    slot: K,
}
#[derive(Clone, Copy)]
struct Num<'p> {
    slot: K,
    c: Option<i64>,
    brand: PhantomData<fn(&'p ()) -> &'p ()>,
}
#[derive(Clone, Copy)]
struct Ptr<'p, T> {
    slot: K,
    b: PhantomData<fn(&'p T) -> &'p T>,
}
struct Record;
struct Block<'a, 'p> {
    g: &'a mut Body,
    brand: PhantomData<fn(&'p ()) -> &'p ()>,
}
type Custom = for<'q> fn(Num<'q>, Num<'q>) -> Option<Num<'q>>;
#[derive(Default)]
struct Body {
    pool: Pool,
    owner: u64,
    width: u32,
    tail: K,
    pending: bool,
    done: bool,
    stamp: u64,
    observed: Option<u64>,
    folder: Option<Custom>,
    constants: HashMap<i64, K>,
    payload: HashMap<K, i64>,
    cold: Option<Box<Cold>>,
    #[cfg(test)]
    inject: bool,
}
impl Body {
    fn new(width: u32) -> Result<Self> {
        if width == 0 || width > 64 {
            return Err(Unavailable);
        }
        static IDS: AtomicU64 = AtomicU64::new(0);
        let owner = IDS
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
            .map_err(|_| Owner)?;
        let mut g = Body {
            owner,
            width,
            ..Body::default()
        };
        for _ in 0..2 {
            g.emit(Code::Arg, 0, 0)?;
        }
        Ok(g)
    }
    fn id(&self, slot: K) -> Id {
        Id {
            function: self.owner,
            slot,
        }
    }
    fn view(&self, id: Id) -> Result<&Row> {
        if self.pending {
            return Err(Interrupted);
        }
        if self.owner != id.function {
            return Err(Owner);
        }
        let row = self.pool.read(id.slot)?;
        if row.op == Code::Gone {
            return Err(Dead);
        }
        Ok(row)
    }
    fn visit<T>(&mut self, f: impl for<'p> FnOnce(Block<'_, 'p>) -> Result<T>) -> Result<T> {
        if self.pending {
            return Err(Interrupted);
        }
        if self.done {
            return Err(Closed);
        }
        f(Block {
            g: self,
            brand: PhantomData,
        })
    }
    fn snapshot(&mut self) -> Result<u64> {
        if self.pending {
            return Err(Interrupted);
        }
        if let Some(t) = self.observed {
            return Ok(t);
        }
        self.stamp = self.stamp.checked_add(1).ok_or(Storage)?;
        self.observed = Some(self.stamp);
        Ok(self.stamp)
    }
    #[inline]
    fn emit(&mut self, op: Code, x: K, y: K) -> Result<K> {
        if self.pending {
            return Err(Interrupted);
        }
        let i = self.pool.plan()?;
        self.pending = true;
        self.observed = None;
        #[cfg(ordered)]
        let linked = !matches!(op, Code::Arg | Code::Const);
        #[cfg(ordered)]
        if linked && self.tail != 0 {
            self.pool.write(self.tail)?.links[1] = i
        }
        self.pool.install(
            i,
            Row {
                op,
                #[cfg(ordered)]
                links: [if linked { self.tail } else { 0 }, 0],
                #[cfg(typed)]
                width: if matches!(op, Code::Slot | Code::Field | Code::Ret | Code::Store) {
                    0
                } else {
                    self.width
                },
                ..Row::default()
            },
        )?;
        #[cfg(ordered)]
        if linked {
            self.tail = i
        }
        if op.arity() > 0 {
            self.pool.attach(i * 2, x)?;
        }
        #[cfg(test)]
        if self.inject {
            panic!("injected after first link")
        }
        if op.arity() == 2 {
            self.pool.attach((i * 2) | 1, y)?;
        }
        self.pending = false;
        Ok(i)
    }
    fn change(&mut self, t: u64, id: Id, rhs: Option<Id>) -> Result<()> {
        if self.observed != Some(t) {
            return Err(Stale);
        }
        let row = *self.view(id)?;
        if row.op != Code::Add {
            return Err(Unavailable);
        }
        let i = id.slot;
        if let Some(new) = rhs {
            let k = self.view(new)?.op;
            if !matches!(
                k,
                Code::Arg | Code::Add | Code::Const | Code::Load | Code::Call
            ) || new.slot >= i && k != Code::Const
            {
                return Err(Unavailable);
            }
        } else {
            if row.head != 0
                || self
                    .cold
                    .as_ref()
                    .is_some_and(|c| c.vars.values().any(|d| *d == id))
            {
                return Err(InUse);
            }
            #[cfg(directory)]
            self.pool.free.try_reserve(1).map_err(|_| Storage)?;
        }
        self.pending = true;
        self.observed = None;
        self.pool.detach(i * 2 + 1)?;
        if let Some(v) = rhs {
            self.pool.attach(i * 2 + 1, v.slot)?
        } else {
            self.pool.detach(i * 2)?;
            #[cfg(ordered)]
            {
                let [a, b] = row.links;
                if a != 0 {
                    self.pool.write(a)?.links[1] = b
                }
                if b != 0 {
                    self.pool.write(b)?.links[0] = a
                } else {
                    self.tail = a
                }
            }
            if let Some(c) = self.cold.as_mut() {
                c.notes.remove(&i);
            }
            self.pool.write(i)?.op = Code::Gone;
            #[cfg(directory)]
            {
                let p = self.pool.loc.get_mut(i as usize).ok_or(Corrupt)?;
                self.pool.free.push(std::mem::replace(p, K::MAX));
            }
        }
        self.pending = false;
        Ok(())
    }
    fn uses(&self, d: K) -> Result<usize> {
        let mut k = self.view(self.id(d))?.head;
        let mut n = 0usize;
        while k != 0 {
            n = n.checked_add(1).ok_or(Corrupt)?;
            k = self.pool.read(k / 2)?.inputs[(k & 1) as usize].next
        }
        Ok(n)
    }
}
impl<'p> Block<'_, 'p> {
    fn num(slot: K, c: Option<i64>) -> Num<'p> {
        Num {
            slot,
            c,
            brand: PhantomData,
        }
    }
    fn resolve(&self, id: Id) -> Result<Num<'p>> {
        let row = self.g.view(id)?;
        #[cfg(typed)]
        if row.width != self.g.width {
            return Err(Unavailable);
        }
        let c = match row.op {
            Code::Arg | Code::Add | Code::Load | Code::Call => None,
            Code::Const => Some(*self.g.payload.get(&id.slot).ok_or(Corrupt)?),
            _ => return Err(Unavailable),
        };
        Ok(Self::num(id.slot, c))
    }
    fn keep(&self, x: Num<'p>) -> Id {
        self.g.id(x.slot)
    }
    fn literal(&mut self, c: i64) -> Result<Num<'p>> {
        let g = &mut self.g;
        let c = if g.width < 64 {
            c & ((1u64 << g.width) - 1) as i64
        } else {
            c
        };
        if let Some(&v) = g.constants.get(&c) {
            return Ok(Self::num(v, Some(c)));
        }
        g.constants.try_reserve(1).map_err(|_| Storage)?;
        g.payload.try_reserve(1).map_err(|_| Storage)?;
        let i = g.emit(Code::Const, 0, 0)?;
        g.payload.insert(i, c);
        g.constants.insert(c, i);
        Ok(Self::num(i, Some(c)))
    }
    #[inline]
    fn add(&mut self, x: Num<'p>, y: Num<'p>) -> Result<Num<'p>> {
        #[cfg(custom)]
        if let Some(f) = self.g.folder
            && let Some(r) = f(x, y)
        {
            return Ok(r);
        }
        if let (Some(a), Some(b)) = (x.c, y.c) {
            return self.literal(a.wrapping_add(b));
        }
        Ok(Self::num(self.g.emit(Code::Add, x.slot, y.slot)?, None))
    }
    fn record(&mut self, v: Num<'p>, s: String, line: usize) -> Result<()> {
        let cold = self.g.cold.get_or_insert_with(Default::default);
        cold.notes.try_reserve(1).map_err(|_| Storage)?;
        cold.notes.insert(v.slot, (s, line));
        Ok(())
    }
    fn assign(&mut self, var: u32, v: Num<'p>) -> Result<()> {
        let id = self.keep(v);
        let cold = self.g.cold.get_or_insert_with(Default::default);
        cold.vars.try_reserve(1).map_err(|_| Storage)?;
        cold.vars.insert(var, id);
        Ok(())
    }
    fn slot(&mut self) -> Result<Ptr<'p, Record>> {
        Ok(Ptr {
            slot: self.g.emit(Code::Slot, 0, 0)?,
            b: PhantomData,
        })
    }
    fn field(&mut self, a: Ptr<'p, Record>) -> Result<Ptr<'p, i64>> {
        Ok(Ptr {
            slot: self.g.emit(Code::Field, a.slot, 0)?,
            b: PhantomData,
        })
    }
    fn store(&mut self, v: Num<'p>, p: Ptr<'p, i64>) -> Result<()> {
        self.g.emit(Code::Store, v.slot, p.slot)?;
        Ok(())
    }
    fn load(&mut self, p: Ptr<'p, i64>) -> Result<Num<'p>> {
        Ok(Self::num(self.g.emit(Code::Load, p.slot, 0)?, None))
    }
    fn call3(&mut self, x: Num<'p>, y: Num<'p>, z: Num<'p>) -> Result<Num<'p>> {
        let r = self.g.emit(Code::Call, x.slot, y.slot)?;
        if let Err(e) = self.g.emit(Code::More, z.slot, 0) {
            self.g.pending = true;
            return Err(e);
        }
        Ok(Self::num(r, None))
    }
    fn ret(self, x: Num<'p>) -> Result<()> {
        self.g.emit(Code::Ret, x.slot, 0)?;
        self.g.done = true;
        Ok(())
    }
}
