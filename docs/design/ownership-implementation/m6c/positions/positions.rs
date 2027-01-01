//! Private-copy laboratory: fixed grammar and two distinct functions.
#![forbid(unsafe_code)]
use super::*;
use crate::{
    BasicBlockLabel, DynBrand as B, IntPredicate, IntValueId, LayoutToken, Linkage, TypedFunctionId,
};
type Id = IntValueId<i32, B>;
type Sig = TypedFunctionId<i32, (i32,), B>;
type Label = SsaBlock<i32, B>;
type Writer<'s, 'm> = SsaBuilder<'s, 'm, B, ConstantFolder, i32>;
type Stamp<'a> = PhantomData<fn(&'a ()) -> &'a ()>;
pub type Var = IntVariable<i32, B>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Policy {
    Recheck,
    Retain,
    Selective,
    Endpoint,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Missing,
    Exact,
    Pending,
    Complete,
    Redirected,
}

struct Body {
    id: Sig,
    state: SsaState<B>,
    at: Label,
}
pub struct Session {
    module: Module<B>,
    auxiliary: Option<Var>,
    compute: Body,
    caller: Body,
    late: Label,
    mid: Label,
}
#[derive(Clone, Copy)]
pub struct Vars {
    pub x: Var,
    pub z: Var,
    pub spare: Var,
    pub peer: Var,
}

fn writer<'s, 'm>(
    key: &'s mut LayoutToken<'m, B>,
    id: Sig,
    state: &'s mut SsaState<B>,
) -> IrResult<Writer<'s, 'm>> {
    SsaBuilder::for_function(key, key.module().resolve(id)?.as_function(), state)
}
impl Session {
    /// A frontend fixture. Only the two session roots below can resume its bodies.
    pub fn new() -> IrResult<(Self, Vars)> {
        Self::fixture(None)
    }
    pub fn fixture(chain: Option<bool>) -> IrResult<(Self, Vars)> {
        let mut module = Module::dynamic("retained")?;
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("compute", Linkage::External)?;
        let h = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
        let mut s = SsaState::for_function(m, m.resolve(f)?.as_function())?;
        let mut t = SsaState::for_function(m, m.resolve(h)?.as_function())?;
        let mut b = writer(&mut key, f, &mut s)?;
        let n = m.resolve(f)?.params().0.id();
        let entry = b.create_block("entry")?;
        let early = b.create_block("early")?;
        let late = b.create_block("late")?;
        let mid = b.create_block("middle")?;
        let via = b.create_block("via")?;
        let alt = b.create_block("alt")?;
        let join = b.create_block("join")?;
        let x = b.declare_int_var::<i32, _>("x");
        let z = b.declare_int_var::<i32, _>("z");
        let spare = b.declare_int_var::<i32, _>("spare");
        b.switch_to_block(entry)?;
        let test = b
            .ins()?
            .int_cmp::<i32, _, _, _>(IntPredicate::Eq, n, 0i32, "zero")?;
        b.cond_br(test, early, late)?;
        b.seal_block(early)?;
        b.seal_block(late)?;
        b.switch_to_block(early)?;
        let auxiliary = chain.map(|_| spare);
        if let Some(var) = auxiliary {
            b.def_int_var(var, n)?;
        }
        b.def_int_var(x, n)?;
        b.br(mid)?;
        b.switch_to_block(mid)?;
        let mid_pending = b.use_int_var(x)?.id();
        if let Some(dependent) = chain {
            // A second pending read will simplify even when mid_pending survives.
            let _earlier_spare = b.use_int_var(spare)?;
            b.def_int_var(spare, if dependent { mid_pending } else { n })?;
        }
        let test = b
            .ins()?
            .int_cmp::<i32, _, _, _>(IntPredicate::Eq, n, 2i32, "two")?;
        b.cond_br(test, alt, via)?;
        b.seal_block(via)?;
        b.seal_block(alt)?;
        for (src, delta) in [(via, 10i32), (alt, 20i32)] {
            b.switch_to_block(src)?;
            let side = b.ins()?.int_add(n, delta, "fee")?;
            b.def_int_var(z, side)?;
            if src == alt {
                b.def_int_var(x, n)?;
            }
            b.br(join)?;
        }
        let mut b = writer(&mut key, h, &mut t)?;
        let input = b.create_block("entry")?;
        let peer = b.declare_int_var::<i32, _>("peer");
        Ok((
            Self {
                module,
                auxiliary,
                compute: Body {
                    id: f,
                    state: s,
                    at: join,
                },
                caller: Body {
                    id: h,
                    state: t,
                    at: input,
                },
                late,
                mid,
            },
            Vars { x, z, spare, peer },
        ))
    }
    fn enter<'x, 'y>(&mut self, policy: Policy) -> IrResult<Pair<'_, 'x, 'y>> {
        let mut key = self.module.layout_token();
        let a = Point::admit(&mut key, &mut self.compute, policy)?;
        let b = Point::admit(&mut key, &mut self.caller, policy)?;
        Ok(Pair {
            key,
            a,
            b,
            auxiliary: self.auxiliary,
            late: self.late,
            mid: self.mid,
        })
    }
    pub fn scoped<T>(
        &mut self,
        policy: Policy,
        f: impl for<'x, 'y> FnOnce(Pair<'_, 'x, 'y>) -> IrResult<T>,
    ) -> IrResult<T> {
        f(self.enter(policy)?)
    }
    pub fn bind<'x, 'y>(
        &mut self,
        policy: Policy,
        _: generativity::Guard<'x>,
        _: generativity::Guard<'y>,
    ) -> IrResult<Pair<'_, 'x, 'y>> {
        self.enter(policy)
    }
    pub fn verified(&self) -> IrResult<String> {
        self.module.verify_borrowed()?;
        Ok(self.module.to_string())
    }
}
pub struct Pair<'m, 'x, 'y> {
    key: LayoutToken<'m, B>,
    auxiliary: Option<Var>,
    a: Point<'m, 'x>,
    b: Point<'m, 'y>,
    late: Label,
    mid: Label,
}
#[derive(Clone, Copy, Debug)]
struct Memo {
    from: ValueSlot,
    links: usize,
    to: Id,
    provisional: Option<ValueSlot>,
}
struct Point<'m, 'd> {
    body: &'m mut Body,
    function: FunctionValue<'m, i32, B>,
    label: BasicBlockLabel<'m, i32, B>,
    slot: ValueSlot,
    arg: Id,
    scope: u64,
    cache: Option<CheckedPredecessors>,
    memo: Option<Memo>,
    policy: Policy,
    origin: Stamp<'d>,
}
impl<'m, 'd> Point<'m, 'd> {
    fn admit(key: &mut LayoutToken<'m, B>, body: &'m mut Body, policy: Policy) -> IrResult<Self> {
        let arg = key.module().resolve(body.id)?.params().0.id();
        let mut b = writer(key, body.id, &mut body.state)?;
        b.switch_to_block(body.at)?;
        let label = b.ins()?.insert_block().label();
        let slot = b.current_block_id()?;
        let function = b.function;
        let scope = b.declaration_scope;
        let cache = b.checked_predecessors;
        Ok(Self {
            body,
            function,
            label,
            slot,
            arg,
            scope,
            cache,
            memo: None,
            policy,
            origin: PhantomData,
        })
    }
    /// Reborrow the real layout for one operation. Only this fixed point can
    /// terminate the block. The late edge always originates at another block.
    fn apply<T>(
        &mut self,
        key: &mut LayoutToken<'m, B>,
        op: impl FnOnce(&mut Writer<'_, 'm>, &mut Option<Memo>) -> IrResult<T>,
    ) -> IrResult<T> {
        if self.policy == Policy::Recheck {
            let mut b = writer(key, self.body.id, &mut self.body.state)?;
            b.switch_to_block(self.body.at)?;
            return op(&mut b, &mut self.memo);
        }
        let mut cursor = SsaCursor::new(key);
        cursor.lab_resume(self.label, ConstantFolder)?;
        // An unwind leaves an empty checked set, never an assumed hit.
        let empty = Some(CheckedPredecessors::Inline([None; 4]));
        let mut b = SsaBuilder {
            function: self.function,
            folder: ConstantFolder,
            cursor,
            state: &mut self.body.state,
            checked_predecessors: std::mem::replace(&mut self.cache, empty),
            declaration_scope: self.scope,
            writer_revision: core::cell::Cell::new(0),
        };
        let result = op(&mut b, &mut self.memo);
        self.cache = b.checked_predecessors;
        result
    }
}
#[derive(Clone, Copy)]
enum Source {
    Fixed(Id),
    Automatic(Id, LabTerm),
}
#[derive(Clone, Copy)]
pub struct Word<'d>(Source, Stamp<'d>);
impl Source {
    fn current(
        self,
        b: &mut Writer<'_, '_>,
        policy: Policy,
        memo: &mut Option<Memo>,
    ) -> IrResult<Id> {
        match self {
            Self::Fixed(id) => {
                if policy == Policy::Recheck {
                    eprintln!("check-fixed");
                    b.ins()?.resolve(id)?;
                }
                Ok(id)
            }
            Self::Automatic(id, term) => {
                if policy == Policy::Recheck {
                    return b.lab_follow(term);
                }
                let links = b.state.resolved.len();
                let memoize = matches!(policy, Policy::Selective | Policy::Endpoint);
                if memoize {
                    // Forwarding keys are added once and never removed during this loan.
                    if links == 0 {
                        eprintln!("no-retirements");
                        return Ok(id);
                    }
                    if let Some(hit) = memo
                        && hit.from == term.start
                    {
                        if hit.links == links {
                            eprintln!("memo");
                            return Ok(hit.to);
                        }
                        if policy == Policy::Endpoint {
                            if hit.provisional.is_none_or(|dest| {
                                eprintln!("endpoint-probe");
                                b.state.created_phis.contains(&dest)
                            }) {
                                eprintln!("survives");
                                hit.links = links;
                                return Ok(hit.to);
                            }
                            eprintln!("retired-again");
                        }
                    }
                }
                eprintln!("link-probe");
                if !b.state.resolved.contains_key(&term.start) {
                    return Ok(id);
                }
                let to = b.lab_follow(term)?;
                if memoize {
                    // lab_follow calls resolve, which compresses the source link to the winner.
                    let mut provisional = None;
                    if policy == Policy::Endpoint {
                        let Some(&dest) = b.state.resolved.get(&term.start) else {
                            return Ok(to);
                        };
                        provisional = b.state.created_phis.contains(&dest).then_some(dest);
                    }
                    *memo = Some(Memo {
                        from: term.start,
                        links,
                        to,
                        provisional,
                    });
                }
                Ok(to)
            }
        }
    }
}
enum Input<'d> {
    Literal(i32),
    Local(Word<'d>),
}
pub struct Addend<'d>(Input<'d>);
impl<'d> From<i32> for Addend<'d> {
    fn from(v: i32) -> Self {
        Self(Input::Literal(v))
    }
}
impl<'d> From<Word<'d>> for Addend<'d> {
    fn from(v: Word<'d>) -> Self {
        Self(Input::Local(v))
    }
}

pub struct Emitter<'s, 'm, 'd> {
    key: &'s mut LayoutToken<'m, B>,
    point: &'s mut Point<'m, 'd>,
}
impl<'m, 'd> Emitter<'_, 'm, 'd> {
    pub fn argument(&self) -> Word<'d> {
        Word(Source::Fixed(self.point.arg), self.point.origin)
    }
    pub fn use_var(&mut self, var: Var) -> IrResult<Word<'d>> {
        let source = self.point.apply(self.key, |b, _| {
            let value = b.use_int_var(var)?;
            let id = value.id();
            let slot = value.slot_trusting_same_module();
            Ok(if b.state.created_phis.contains(&slot) {
                Source::Automatic(id, b.lab_term(id)?)
            } else {
                Source::Fixed(id)
            })
        })?;
        Ok(Word(source, self.point.origin))
    }
    pub fn assign(&mut self, var: Var, x: Word<'d>) -> IrResult<()> {
        let policy = self.point.policy;
        self.point.apply(self.key, |b, memo| {
            let v = x.0.current(b, policy, memo)?;
            b.def_int_var(var, v)
        })
    }
    pub fn int_add(&mut self, x: Word<'d>, y: impl Into<Addend<'d>>) -> IrResult<Word<'d>> {
        let policy = self.point.policy;
        let y = y.into();
        let result = self.point.apply(self.key, |b, memo| {
            let left = x.0.current(b, policy, memo)?;
            let (id, other) = match y.0 {
                Input::Literal(n) => (b.ins()?.int_add(left, n, "sum")?, None),
                Input::Local(v) => {
                    let right = v.0.current(b, policy, memo)?;
                    (b.ins()?.int_add(left, right, "sum")?, Some((right, v.0)))
                }
            };
            // Only default folding here. Keep identity reuse provisional.
            if id == left {
                return Ok(x.0);
            }
            if let Some((right, origin)) = other
                && id == right
            {
                return Ok(origin);
            }
            Ok(Source::Fixed(id))
        })?;
        Ok(Word(result, self.point.origin))
    }
    pub fn folded(&mut self) -> IrResult<Word<'d>> {
        let id = self.point.apply(self.key, |b, _| {
            b.ins()?.int_add::<i32, _, _, _>(2i32, 3i32, "folded")
        })?;
        Ok(Word(Source::Fixed(id), self.point.origin))
    }
    fn ret(self, x: Word<'d>) -> IrResult<()> {
        let policy = self.point.policy;
        self.point.apply(self.key, |b, memo| {
            let id = x.0.current(b, policy, memo)?;
            b.ret(id)
        })
    }
}

impl<'m, 'x, 'y> Pair<'m, 'x, 'y> {
    pub fn first(&mut self) -> Emitter<'_, 'm, 'x> {
        Emitter {
            key: &mut self.key,
            point: &mut self.a,
        }
    }
    pub fn second(&mut self) -> Emitter<'_, 'm, 'y> {
        Emitter {
            key: &mut self.key,
            point: &mut self.b,
        }
    }
    pub fn call_compute(&mut self, n: Word<'y>) -> IrResult<Word<'y>> {
        let policy = self.b.policy;
        let f = self.a.body.id;
        let id = self.b.apply(&mut self.key, |b, memo| {
            let v = n.0.current(b, policy, memo)?;
            let w = b.ins()?;
            let call = w.call(f, (v,), "recur")?;
            Ok(w.resolve(call)?.result().id())
        })?;
        Ok(Word(Source::Fixed(id), self.b.origin))
    }
    pub fn seal_join(&mut self) -> IrResult<()> {
        let at = self.a.body.at;
        self.a.apply(&mut self.key, |b, _| b.seal_block(at))
    }
    pub fn seal_mid(&mut self) -> IrResult<()> {
        let at = self.mid;
        self.a.apply(&mut self.key, |b, _| b.seal_block(at))
    }
    pub fn late_edge(&mut self, var: Var, unequal: bool) -> IrResult<()> {
        let body = &mut self.a.body;
        let mut b = writer(&mut self.key, body.id, &mut body.state)?;
        b.switch_to_block(self.late)?;
        let n = self.a.arg;
        if let Some(aux) = self.auxiliary {
            b.def_int_var(aux, n)?;
        }
        let value = if unequal {
            b.ins()?.int_add(n, 1i32, "more")?
        } else {
            n
        };
        b.def_int_var(var, value)?;
        b.br(self.mid)
    }
    pub fn ret_first(mut self, x: Word<'x>) -> IrResult<Last<'m, 'y>> {
        self.first().ret(x)?;
        Ok(Last {
            key: self.key,
            point: self.b,
        })
    }
}
pub struct Last<'m, 'd> {
    key: LayoutToken<'m, B>,
    point: Point<'m, 'd>,
}
impl<'m, 'd> Last<'m, 'd> {
    pub fn emitter(&mut self) -> Emitter<'_, 'm, 'd> {
        Emitter {
            key: &mut self.key,
            point: &mut self.point,
        }
    }
    pub fn ret(mut self, v: Word<'d>) -> IrResult<()> {
        self.emitter().ret(v)
    }
}

// Diagnostic access only. No raw IDs are made public.
fn status(state: &SsaState<B>, slot: ValueSlot) -> Status {
    if state.resolved.contains_key(&slot) {
        return Status::Redirected;
    }
    if !state.created_phis.contains(&slot) {
        return Status::Exact;
    }
    if state
        .incomplete_phis
        .values()
        .flatten()
        .any(|(_, p)| *p == slot)
    {
        Status::Pending
    } else {
        Status::Complete
    }
}

impl<'d> Emitter<'_, '_, 'd> {
    pub fn peek(&self, v: Var) -> IrResult<Status> {
        self.key.module().core_ref().require_coherent()?;
        let state = &self.point.body.state;
        if v.owner != state.id
            || state
                .vars
                .get(v.index.slot)
                .is_none_or(|var| var.scope != v.index.scope)
        {
            return Err(IrError::SsaForeignVariable);
        }
        Ok(state
            .current_def
            .get(&(self.point.slot, v.index))
            .map_or(Status::Missing, |&id| status(state, id)))
    }
    pub fn inspect(&self, x: Word<'d>) -> IrResult<Status> {
        let m = self.key.module();
        m.core_ref().require_coherent()?;
        match x.0 {
            Source::Fixed(id) => {
                m.resolve(id)?;
                Ok(Status::Exact)
            }
            Source::Automatic(id, term) => {
                let status = status(&self.point.body.state, term.start);
                match (status, m.resolve(id)) {
                    (Status::Redirected, Err(IrError::ErasedValueId)) => Ok(status),
                    (_, Err(e)) => Err(e),
                    (_, Ok(_)) => {
                        assert_ne!(status, Status::Redirected);
                        Ok(status)
                    }
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    clock: (u64, bool, u64, bool, String),
    records: String,
    seals: Vec<bool>,
    cursors: String,
    ir: String,
    memo: String,
}
impl Pair<'_, '_, '_> {
    pub fn snapshot(&self) -> IrResult<Snapshot> {
        let m = self.key.module();
        m.core_ref().require_coherent()?;
        let sa = &self.a.body.state;
        let sb = &self.b.body.state;
        let seals = sa
            .block_order
            .iter()
            .chain(sb.block_order.iter())
            .map(|&s| {
                crate::basic_block::block_data(m.capability_ref(), s)
                    .incoming_closed
                    .get()
            })
            .collect();
        Ok(Snapshot {
            clock: m.core_ref().lab_stamp(),
            records: format!("{sa:?} {sb:?}"),
            seals,
            cursors: format!(
                "{:?} {:?} {} {}",
                self.a.body.at, self.b.body.at, self.a.scope, self.b.scope
            ),
            ir: m.to_string(),
            memo: format!("{:?} {:?}", self.a.memo, self.b.memo),
        })
    }
    pub fn counts(&self) -> IrResult<(usize, usize, usize, usize)> {
        self.key.module().core_ref().require_coherent()?;
        let state = &self.a.body.state;
        Ok((
            state.created_phis.len(),
            state.incomplete_phis.values().map(Vec::len).sum(),
            state.resolved.len(),
            state.filled.len(),
        ))
    }
}

pub fn sizes() -> [usize; 5] {
    [
        size_of::<Id>(),
        size_of::<Word>(),
        size_of::<Point>(),
        size_of::<Option<Memo>>(),
        size_of::<Emitter>(),
    ]
}
