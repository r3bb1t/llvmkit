//! Experimental module in the temporary SSA builder. No production edits.
#![forbid(unsafe_code)]
use super::*;
use crate::basic_block::{ParameterPhi, block_data};
use crate::publication_cell::{PublicationCell, PublicationStorage};
use crate::{DynBrand as B, IntPredicate, IrBuilder, TypedFunctionId};

type Label = SsaBlock<i32, B>;
type Sig = TypedFunctionId<i32, (i32,), B>;
type Writer<'s, 'm> = SsaBuilder<'s, 'm, B, ConstantFolder, i32>;
type Decl = BlockId<i32, B, (i32, i32)>;
pub type Var = IntVariable<i32, B>;

// The issuer carries the actual admitted columns with the only way to
// supply a mixed terminator. Ordinary edges must have no declared inputs.
pub(super) struct Group<'m> {
    dst: ValueSlot,
    columns: [ParameterPhi<'m>; 2],
    operands: [ValueSlot; 2],
    count: usize,
}
pub(super) struct Prepared<'m> {
    kind: InstructionKindData,
    groups: Batch<'m>,
}
pub(super) enum Batch<'m> {
    Plain,
    One(Group<'m>),
    Switch(Vec<Group<'m>>),
}
fn columns<'m, T: ModuleBrand>(
    m: ModuleRef<'m, T>,
    dst: ValueSlot,
) -> IrResult<[ParameterPhi<'m>; 2]> {
    let block = block_data(m, dst);
    if block.typed_parameter_count() != Some(2) {
        return Err(IrError::RetiredBlockParameters);
    }
    let list = block.instructions.borrow();
    let mut ids = list.iter();
    let mut next = || {
        let id = ids.next().ok_or(IrError::RetiredBlockParameters)?;
        let data = m.live_value_data(id)?;
        let crate::value::ValueKindData::Instruction(inst) = &data.kind else {
            return Err(IrError::RetiredBlockParameters);
        };
        let InstructionKindData::Phi(payload) = &inst.kind else {
            return Err(IrError::RetiredBlockParameters);
        };
        Ok(ParameterPhi {
            id,
            ty: data.ty,
            payload,
        })
    };
    Ok([next()?, next()?])
}
impl<'m> Prepared<'m> {
    pub(super) fn plain(kind: InstructionKindData) -> Self {
        Self {
            kind,
            groups: Batch::Plain,
        }
    }
    pub(super) fn unpack(self) -> (InstructionKindData, Batch<'m>) {
        (self.kind, self.groups)
    }
}
impl Group<'_> {
    fn reserve(&self) -> IrResult<()> {
        for col in &self.columns {
            crate::instr_types::HungOffOperands::Phi
                .require_room(col.payload.incoming.borrow().len(), self.count)?;
        }
        Ok(())
    }
    fn write(&self, edit: &crate::module::PendingSemanticEdit<'_>, src: ValueSlot) {
        for _ in 0..self.count {
            for (col, v) in self.columns.iter().zip(self.operands) {
                edit.append_checked_phi_incoming(col.payload, col.id, v, src);
                eprintln!("registered");
            }
        }
    }
}
impl Batch<'_> {
    pub(super) fn write(self, edit: &crate::module::PendingSemanticEdit<'_>, src: ValueSlot) {
        match self {
            Self::Plain => {}
            Self::One(g) => g.write(edit, src),
            Self::Switch(groups) => {
                for g in groups {
                    g.write(edit, src)
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct Plain(Label);
#[derive(Clone, Copy)]
pub struct Target {
    label: Label,
    typed: Decl,
    params: [LabInt; 2],
}
#[derive(Clone, Copy)]
pub struct Point(Label);
impl From<Plain> for Point {
    fn from(p: Plain) -> Point {
        Point(p.0)
    }
}
impl From<Target> for Point {
    fn from(p: Target) -> Point {
        Point(p.label)
    }
}

pub struct Session {
    module: Module<B>,
    fun: Sig,
    state: SsaState<B>,
    arg: LabInt,
}
impl Session {
    pub fn new() -> IrResult<Self> {
        let mut module = Module::dynamic("mixed")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fun = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", crate::Linkage::External)?;
        let f = m.resolve(fun)?;
        let arg = f.params().0.id();
        let state = SsaState::for_function(m, f.as_function())?;
        Ok(Self {
            module,
            fun,
            state,
            arg,
        })
    }
    pub fn plain(&mut self, name: &str) -> IrResult<Plain> {
        let mut k = self.module.layout_token();
        let f = k.module().resolve(self.fun)?.as_function();
        Ok(Plain(
            SsaBuilder::for_function(&mut k, f, &mut self.state)?.create_block(name)?,
        ))
    }
    pub fn target(&mut self, name: &str) -> IrResult<Target> {
        if self.state.block_order.is_empty() {
            return Err(IrError::SsaForeignBlock);
        }
        let mut k = self.module.layout_token();
        let f = k.module().resolve(self.fun)?.as_function();
        let (bb, (x, y)) =
            IrBuilder::new_for::<i32>(&mut k).append_block_typed::<(i32, i32), _, _>(f, name)?;
        let typed = bb.id();
        let slot = bb.slot_trusting_same_module();
        self.state.block_order.push(slot);
        self.state.preds.entry(slot).or_default();
        let label = Label {
            id: typed.erase_params(),
            owner: self.state.id,
        };
        Ok(Target {
            typed,
            label,
            params: [x.id(), y.id()],
        })
    }
    pub fn variable(&mut self, name: &str) -> IrResult<Var> {
        let mut k = self.module.layout_token();
        let f = k.module().resolve(self.fun)?.as_function();
        Ok(SsaBuilder::for_function(&mut k, f, &mut self.state)?.declare_int_var::<i32, _>(name))
    }
    pub fn seal(&mut self, p: impl Into<Point>) -> IrResult<()> {
        let mut k = self.module.layout_token();
        let f = k.module().resolve(self.fun)?.as_function();
        SsaBuilder::for_function(&mut k, f, &mut self.state)?.seal_block(p.into().0)
    }
    pub fn function(&mut self) -> FunctionBuilder<'_> {
        FunctionBuilder {
            key: self.module.layout_token(),
            fun: self.fun,
            state: &mut self.state,
            arg: self.arg,
        }
    }
    pub fn at<T>(
        &mut self,
        p: impl Into<Point>,
        f: impl for<'d> FnOnce(Block<'_, '_, 'd>) -> IrResult<T>,
    ) -> IrResult<T> {
        f(self.function().enter(p.into())?)
    }
    pub fn verified(&self) -> IrResult<String> {
        self.module.verify_borrowed()?;
        Ok(self.module.to_string())
    }
}
pub struct FunctionBuilder<'m> {
    key: crate::LayoutToken<'m, B>,
    fun: Sig,
    state: &'m mut SsaState<B>,
    arg: LabInt,
}
impl<'m> FunctionBuilder<'m> {
    fn enter<'s, 'd>(&'s mut self, point: Point) -> IrResult<Block<'s, 'm, 'd>> {
        let f = self.key.module().resolve(self.fun)?.as_function();
        let mut b = SsaBuilder::for_function(&mut self.key, f, self.state)?;
        b.switch_to_block(point.0)?;
        Ok(Block {
            b,
            point,
            n: self.arg,
            origin: PhantomData,
        })
    }
    pub fn block<'s, 'd>(
        &'s mut self,
        p: impl Into<Point>,
        _: generativity::Guard<'d>,
    ) -> IrResult<Block<'s, 'm, 'd>> {
        self.enter(p.into())
    }
}
type Stamp<'d> = PhantomData<fn(&'d ()) -> &'d ()>;
pub struct Block<'s, 'm, 'd> {
    b: Writer<'s, 'm>,
    point: Point,
    n: LabInt,
    origin: Stamp<'d>,
}

#[derive(Clone, Copy)]
pub struct Word<'d> {
    id: LabInt,
    auto: Option<LabTerm>,
    origin: Stamp<'d>,
}
#[derive(Clone, Copy)]
pub struct Saved {
    term: LabTerm,
    original: LabInt,
}
#[derive(Clone, Copy)]
pub struct Edge<'d> {
    to: Target,
    pair: (Word<'d>, Word<'d>),
}
impl Target {
    pub fn call<'d>(self, pair: (Word<'d>, Word<'d>)) -> Edge<'d> {
        Edge { to: self, pair }
    }
}
impl<'m, 'd> Block<'_, 'm, 'd> {
    fn fixed(&self, id: LabInt) -> Word<'d> {
        Word {
            id,
            auto: None,
            origin: self.origin,
        }
    }
    pub fn argument(&self) -> Word<'d> {
        self.fixed(self.n)
    }
    pub fn params(&self, t: Target) -> IrResult<(Word<'d>, Word<'d>)> {
        if self.point.0 != t.label {
            return Err(IrError::SsaForeignBlock);
        }
        Ok((self.fixed(t.params[0]), self.fixed(t.params[1])))
    }
    fn current(&mut self, v: Word<'d>) -> IrResult<LabInt> {
        self.b.cursor.module().core_ref().require_coherent()?;
        if let Some(t) = v.auto
            && self.b.state.resolved.contains_key(&t.start)
        {
            return self.b.lab_follow(t);
        }
        Ok(v.id)
    }
    fn wrap(&self, id: LabInt) -> IrResult<Word<'d>> {
        let start = id.erase_shape().slot_in(self.b.module_ref())?;
        let auto = self
            .b
            .state
            .created_phis
            .contains(&start)
            .then_some(LabTerm {
                start,
                owner: self.b.id(),
            });
        Ok(Word {
            id,
            auto,
            origin: self.origin,
        })
    }
    pub fn retain(&mut self, v: Word<'d>) -> IrResult<Saved> {
        let term = if let Some(term) = v.auto {
            term
        } else {
            self.b.lab_term(v.id)?
        };
        Ok(Saved {
            term,
            original: v.id,
        })
    }
    pub fn resolve(&mut self, v: Saved) -> IrResult<Word<'d>> {
        let (id, _) = self.b.lab_prove(v.term)?;
        self.wrap(id)
    }
    pub fn use_var(&mut self, var: Var) -> IrResult<Word<'d>> {
        let id = self.b.use_int_var(var)?.id();
        self.wrap(id)
    }
    pub fn assign(&mut self, var: Var, v: Word<'d>) -> IrResult<()> {
        let id = self.current(v)?;
        self.b.def_int_var(var, id)
    }
    pub fn int_add(&mut self, x: Word<'d>, y: impl Into<Operand<'d>>) -> IrResult<Word<'d>> {
        let a = self.current(x)?;
        let id = match y.into() {
            Operand::Local(v) => {
                let b = self.current(v)?;
                self.b.ins()?.int_add(a, b, "add")?
            }
            Operand::Int(n) => self.b.ins()?.int_add(a, n, "add")?,
        };
        self.wrap(id)
    }
    pub fn mul(&mut self, x: Word<'d>, n: i32) -> IrResult<Word<'d>> {
        let a = self.current(x)?;
        let id = self.b.ins()?.int_mul(a, n, "mul")?;
        self.wrap(id)
    }
    pub fn ret(mut self, v: Word<'d>) -> IrResult<()> {
        let id = self.current(v)?;
        self.b.ret(id)
    }
    pub fn br(mut self, dest: Plain) -> IrResult<()> {
        self.b.br(dest.0)
    }
    pub fn if_zero(mut self, v: Word<'d>, yes: Plain, no: Plain) -> IrResult<()> {
        let id = self.current(v)?;
        let c = self
            .b
            .ins()?
            .int_cmp::<i32, _, _, _>(IntPredicate::Eq, id, 0i32, "zero")?;
        self.b.cond_br(c, yes.0, no.0)
    }
    fn operands(&mut self, edge: Edge<'d>) -> IrResult<[ValueSlot; 2]> {
        eprintln!("lower-row");
        let (x, y) = edge.pair;
        Ok([
            self.current(x)?
                .erase_shape()
                .slot_in(self.b.module_ref())?,
            self.current(y)?
                .erase_shape()
                .slot_in(self.b.module_ref())?,
        ])
    }
    fn group(&mut self, edge: Edge<'d>) -> IrResult<Group<'m>> {
        let dst = self.b.admit_target(&edge.to.label)?;
        let operands = self.operands(edge)?;
        let columns = columns(self.b.module_ref(), dst)?;
        eprintln!("project");
        Ok(Group {
            dst,
            operands,
            columns,
            count: 1,
        })
    }
    pub fn br_call(mut self, edge: Edge<'d>) -> IrResult<()> {
        let g = self.group(edge)?;
        g.reserve()?;
        let kind = InstructionKindData::Br(BranchInstData {
            kind: PublicationStorage::new(BranchKind::Unconditional(g.dst)),
        });
        self.b.terminate_prepared(Prepared {
            kind,
            groups: Batch::One(g),
        })
    }
    pub fn switch(self, v: Word<'d>, default: Edge<'d>, cases: &[(i32, Edge<'d>)]) -> IrResult<()> {
        self.switch_impl::<true>(v, default, cases)
    }
    pub fn conservative_switch(
        self,
        v: Word<'d>,
        default: Edge<'d>,
        cases: &[(i32, Edge<'d>)],
    ) -> IrResult<()> {
        self.switch_impl::<false>(v, default, cases)
    }
    fn switch_impl<const REUSE: bool>(
        mut self,
        v: Word<'d>,
        default: Edge<'d>,
        cases: &[(i32, Edge<'d>)],
    ) -> IrResult<()> {
        let cond = self
            .current(v)?
            .erase_shape()
            .slot_in(self.b.module_ref())?;
        crate::instr_types::HungOffOperands::Switch.require_room(0, cases.len())?;
        let mut groups = vec![self.group(default)?];
        let mut by_label =
            std::collections::HashMap::from([(default.to.label, (0usize, default.pair))]);
        let mut keys = std::collections::BTreeSet::new();
        let mut order = Vec::with_capacity(cases.len());
        for &(k, e) in cases {
            if !keys.insert(k) {
                return Err(IrError::DuplicateSwitchCase);
            }
            let idx = if let Some(&(i, prior)) = by_label.get(&e.to.label) {
                let identical = prior.0.id == e.pair.0.id && prior.1.id == e.pair.1.id;
                if !(REUSE && identical) && self.operands(e)? != groups[i].operands {
                    return Err(IrError::AmbiguousPhiIncoming {
                        block: block_name(self.b.module_ref(), self.b.current_block_id()?),
                    });
                }
                groups[i].count += 1;
                i
            } else {
                let idx = groups.len();
                groups.push(self.group(e)?);
                by_label.insert(e.to.label, (idx, e.pair));
                idx
            };
            order.push((k, idx));
        }
        for g in &groups {
            g.reserve()?;
        }
        let mut payload = SwitchInstData::new(cond, groups[0].dst);
        for (k, i) in order {
            let value = self
                .b
                .cursor
                .module()
                .i32_type()
                .const_int(k)
                .slot_trusting_same_module();
            payload
                .cases
                .get_mut()
                .push((PublicationCell::new(value), groups[i].dst));
        }
        self.b.terminate_prepared(Prepared {
            kind: InstructionKindData::Switch(payload),
            groups: Batch::Switch(groups),
        })
    }
}
pub enum Operand<'d> {
    Local(Word<'d>),
    Int(i32),
}
impl<'d> From<Word<'d>> for Operand<'d> {
    fn from(v: Word<'d>) -> Self {
        Self::Local(v)
    }
}
impl<'d> From<i32> for Operand<'d> {
    fn from(n: i32) -> Self {
        Self::Int(n)
    }
}

// Independent diagnostic reader. No completing, chasing or shortening a path.
#[derive(Debug, PartialEq, Eq)]
pub struct State {
    pub declared: [usize; 2],
    pub automatic: Vec<usize>,
    pub pending: usize,
    pub redirects: usize,
    pub closed: bool,
    pub predecessors: usize,
}
fn snapshot(module: &Module<B>, ssa: &SsaState<B>) -> IrResult<String> {
    module.core_ref().require_coherent()?;
    let m = module.capability_ref();
    let mut state = format!("{:?} {:?} {}", module.core_ref().mixed_clock(), ssa, module);
    for &id in &ssa.block_order {
        let data = block_data(m, id);
        state += &format!(
            "{:?} {:?} {:?}",
            data.incoming_closed.get(),
            data.typed_parameter_count(),
            m.module()
                .context()
                .use_list_of(id)
                .borrow()
                .iter()
                .collect::<Vec<_>>()
        );
        for inst in data.instructions.borrow().iter() {
            state += &format!(
                "{:?}",
                m.module()
                    .context()
                    .use_list_of(inst)
                    .borrow()
                    .iter()
                    .collect::<Vec<_>>()
            );
        }
    }
    Ok(state)
}
impl Block<'_, '_, '_> {
    pub fn snapshot(&self) -> IrResult<String> {
        snapshot(self.b.cursor.module(), self.b.state)
    }
}
impl Session {
    pub fn snapshot(&self) -> IrResult<String> {
        snapshot(&self.module, &self.state)
    }
    pub fn retired(&self, s: Saved) -> IrResult<bool> {
        self.module.core_ref().require_coherent()?;
        if self.state.id != s.term.owner {
            return Err(IrError::SsaForeignFunction);
        }
        let followed = self.state.resolved.contains_key(&s.term.start);
        match self.module.resolve(s.original) {
            Ok(_) => assert!(!followed),
            Err(IrError::ErasedValueId) => assert!(followed),
            Err(e) => return Err(e),
        }
        Ok(followed)
    }
    pub fn inspect(&self, t: Target) -> IrResult<State> {
        self.module.core_ref().require_coherent()?;
        if self.state.id != t.label.owner {
            return Err(IrError::SsaForeignBlock);
        }
        let m = self.module.capability_ref();
        self.module.resolve(t.typed)?;
        let slot = t.typed.slot_in(m)?;
        let data = block_data(m, slot);
        let preds = &self.state.preds[&slot];
        let ctx = m.module().context();
        let mut declared = [0; 2];
        let mut automatic = vec![];
        let mut pending = 0;
        let mut sources = std::collections::HashMap::new();
        for src in preds {
            *sources.entry(*src).or_insert(0usize) += 1;
        }
        // Inspect the physical head, without using the issuer's projection.
        let mut physical = 0;
        for id in data.instructions.borrow().iter() {
            let crate::value::ValueKindData::Instruction(inst) = &ctx.value_data(id).kind else {
                panic!("not an instruction")
            };
            let InstructionKindData::Phi(p) = &inst.kind else {
                continue;
            };
            let incoming = p.incoming.borrow();
            if physical < 2 {
                assert_eq!(id, t.params[physical].erase_shape().slot_in(m)?);
                assert!(!self.state.created_phis.contains(&id));
                declared[physical] = incoming.len();
            } else {
                assert!(self.state.created_phis.contains(&id));
                automatic.push(incoming.len());
            }
            physical += 1;
            let waiting = self
                .state
                .incomplete_phis
                .get(&slot)
                .is_some_and(|v| v.iter().any(|(_, i)| *i == id));
            if waiting {
                assert!(incoming.is_empty());
                assert!(physical > 2);
                pending += 1;
            }
            let mut rows = std::collections::HashMap::new();
            let mut by_source = std::collections::HashMap::new();
            let mut uses = std::collections::HashMap::new();
            for (value, src) in incoming.iter() {
                *rows.entry(*src).or_insert(0usize) += 1;
                if let Some(first) = by_source.insert(*src, value.get()) {
                    assert_eq!(first, value.get());
                }
                *uses.entry(value.get()).or_insert(0usize) += 1;
            }
            if !waiting {
                assert_eq!(rows, sources)
            }
            for (v, k) in uses {
                let recorded = ctx
                    .use_list_of(v)
                    .borrow()
                    .iter()
                    .filter(|edge| matches!(edge,crate::value::ValueUse::Instruction(u) if *u==id))
                    .count();
                assert_eq!(recorded, k);
            }
        }
        assert!(physical >= 2);
        let actual = ctx
            .use_list_of(slot)
            .borrow()
            .iter()
            .filter(|edge| matches!(edge, crate::value::ValueUse::Instruction(_)))
            .count();
        assert_eq!(actual, preds.len());
        Ok(State {
            declared,
            automatic,
            pending,
            redirects: self.state.resolved.len(),
            closed: data.incoming_closed.get(),
            predecessors: preds.len(),
        })
    }
}

// Compare simplifying a use with retiring the physical parameter.
// Column ordinals need no fresh global identity while the signature is fixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parameter {
    owner: SsaBuilderId,
    block: Decl,
    ordinal: usize,
}
impl Target {
    pub fn keys(self) -> (Parameter, Parameter) {
        let key = |ordinal| Parameter {
            owner: self.label.owner,
            block: self.typed,
            ordinal,
        };
        (key(0), key(1))
    }
}
impl Session {
    pub fn shortcut(&self, p: Parameter) -> IrResult<Option<Saved>> {
        self.module.core_ref().require_coherent()?;
        if self.state.id != p.owner {
            return Err(IrError::SsaForeignBlock);
        }
        self.module.resolve(p.block)?;
        let m = self.module.capability_ref();
        let dst = p.block.slot_in(m)?;
        if !block_data(m, dst).incoming_closed.get() {
            return Ok(None);
        }
        let columns = columns(m, dst)?;
        let col = &columns[p.ordinal];
        let mut candidate = None;
        for (v, _) in col.payload.incoming.borrow().iter() {
            let v = v.get();
            if v == col.id {
                continue;
            }
            if candidate.is_some_and(|prev| prev != v) {
                return Ok(None);
            }
            candidate = Some(v);
        }
        let Some(start) = candidate else {
            return Ok(None);
        };
        let d = m.live_value_data(start)?;
        let original = IntValue::<'_, i32, _>::try_from(Value::from_parts(start, m, d.ty))?.id();
        // This is a candidate for explicit resolution. It does not confer availability.
        Ok(Some(Saved {
            term: LabTerm {
                owner: self.state.id,
                start,
            },
            original,
        }))
    }

    // Destructive comparison only after ending the entire fixed grammar.
    // No open writer survives. Only a known function argument can win here.
    pub fn retire_for_comparison(mut self, t: Target) -> IrResult<Closed> {
        let (first, second) = t.keys();
        if self.shortcut(first)?.is_none_or(|v| v.original != self.arg)
            || !self.state.incomplete_phis.is_empty()
            || self
                .state
                .block_order
                .iter()
                .any(|id| !self.state.filled.contains(id))
        {
            return Err(crate::BuilderError::OperandUnavailable.into());
        }
        self.module.verify_borrowed()?;
        let key = self.module.layout_token();
        let m = key.module().capability_ref();
        let old = t.params[0].erase_shape().slot_in(m)?;
        let winner = self.arg.erase_shape().slot_in(m)?;
        let inst = Instruction::<Attached, B>::from_parts(old, m);
        inst.as_view()
            .require_debug_record_destination(t.typed.slot_in(m)?)?;
        let edit = key.publication_authority().begin_semantic_edit()?;
        inst.replace_and_erase_in(&edit, winner);
        edit.complete();
        assert!(matches!(
            self.module.resolve(t.params[0]),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(
            self.module.resolve(t.typed),
            Err(IrError::RetiredBlockParameters)
        ));
        self.module.resolve(t.typed.erase_params())?;
        self.module.resolve(t.params[1])?;
        self.module.verify_borrowed()?;
        Ok(Closed {
            module: self.module,
            columns: [(first, self.arg), (second, t.params[1])],
        })
    }
}
// This alternative pays for logical correspondence. No incoming values
// are duplicated. The research readout exposes only existence checks.
pub struct Closed {
    module: Module<B>,
    columns: [(Parameter, LabInt); 2],
}
impl Closed {
    pub fn check(&self, p: Parameter) -> IrResult<()> {
        let (known, id) = self.columns[p.ordinal];
        if p != known {
            return Err(IrError::SsaForeignBlock);
        }
        self.module.resolve(id)?;
        Ok(())
    }
    pub fn verified(&self) -> IrResult<String> {
        self.module.verify_borrowed()?;
        Ok(self.module.to_string())
    }
}
pub fn sizes() -> [usize; 4] {
    [
        size_of::<Decl>(),
        size_of::<LabInt>(),
        size_of::<Parameter>(),
        size_of::<[(Parameter, LabInt); 2]>(),
    ]
}
