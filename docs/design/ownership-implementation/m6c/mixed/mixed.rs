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

// All arguments come from the same invariant source point. This row
// lives only until the single terminator operation commits or refuses.
pub(super) struct Row {
    dst: ValueSlot,
    operands: [ValueSlot; 2],
}
struct Group<'m> {
    dst: ValueSlot,
    columns: [ParameterPhi<'m>; 2],
    operands: [ValueSlot; 2],
    count: usize,
}
pub(super) struct Batch<'m>(Vec<Group<'m>>);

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
pub(super) fn prepare<'m, T: ModuleBrand>(
    m: ModuleRef<'m, T>,
    targets: &[ValueSlot],
    rows: &[Row],
) -> IrResult<Batch<'m>> {
    let mut groups: Vec<Group<'m>> = Vec::new();
    if rows.is_empty() {
        for &dst in targets {
            crate::basic_block::require_no_block_parameters(m, dst)?;
        }
        return Ok(Batch(groups));
    }
    if targets.len() != rows.len() {
        return Err(IrError::SsaForeignBlock);
    }
    for (&dst, row) in targets.iter().zip(rows) {
        if row.dst != dst {
            return Err(IrError::SsaForeignBlock);
        }
        if let Some(g) = groups.iter_mut().find(|g| g.dst == dst) {
            if g.operands != row.operands {
                return Err(IrError::AmbiguousPhiIncoming {
                    block: crate::ssa_builder::block_name(m, dst),
                });
            }
            g.count += 1;
        } else {
            eprintln!("project");
            let columns = columns(m, dst)?;
            groups.push(Group {
                dst,
                columns,
                operands: row.operands,
                count: 1,
            });
        }
    }
    for g in &groups {
        for col in &g.columns {
            crate::instr_types::HungOffOperands::Phi
                .require_room(col.payload.incoming.borrow().len(), g.count)?;
        }
    }
    Ok(Batch(groups))
}
impl Batch<'_> {
    pub(super) fn write(self, edit: &crate::module::PendingSemanticEdit<'_>, src: ValueSlot) {
        for g in self.0 {
            for _ in 0..g.count {
                for (col, v) in g.columns.iter().zip(g.operands) {
                    edit.append_checked_phi_incoming(col.payload, col.id, v, src);
                    eprintln!("registered");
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
impl<'d> Block<'_, '_, 'd> {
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
    fn row(&mut self, edge: Edge<'d>) -> IrResult<Row> {
        let dst = self.b.admit_target(&edge.to.label)?;
        let (x, y) = edge.pair;
        let x = self
            .current(x)?
            .erase_shape()
            .slot_in(self.b.module_ref())?;
        let y = self
            .current(y)?
            .erase_shape()
            .slot_in(self.b.module_ref())?;
        Ok(Row {
            dst,
            operands: [x, y],
        })
    }
    pub fn br_call(mut self, edge: Edge<'d>) -> IrResult<()> {
        let row = self.row(edge)?;
        let kind = BranchKind::Unconditional(row.dst);
        self.b.terminate_rows(
            InstructionKindData::Br(BranchInstData {
                kind: PublicationStorage::new(kind),
            }),
            &[row],
        )
    }
    pub fn switch(
        mut self,
        v: Word<'d>,
        default: Edge<'d>,
        cases: &[(i32, Edge<'d>)],
    ) -> IrResult<()> {
        let cond = self
            .current(v)?
            .erase_shape()
            .slot_in(self.b.module_ref())?;
        let mut rows = vec![self.row(default)?];
        let mut keys = std::collections::BTreeSet::new();
        for &(k, e) in cases {
            if !keys.insert(k) {
                return Err(IrError::DuplicateSwitchCase);
            }
            rows.push(self.row(e)?);
        }
        crate::instr_types::HungOffOperands::Switch.require_room(0, cases.len())?;
        let mut payload = SwitchInstData::new(cond, rows[0].dst);
        // Validate repeated sources before materializing any case constant.
        for (i, row) in rows.iter().enumerate() {
            if rows[..i]
                .iter()
                .any(|r| r.dst == row.dst && r.operands != row.operands)
            {
                return Err(IrError::AmbiguousPhiIncoming {
                    block: block_name(self.b.module_ref(), self.b.current_block_id()?),
                });
            }
        }
        for ((key, _), row) in cases.iter().zip(&rows[1..]) {
            let k = self
                .b
                .cursor
                .module()
                .i32_type()
                .const_int(*key)
                .slot_trusting_same_module();
            payload
                .cases
                .get_mut()
                .push((PublicationCell::new(k), row.dst));
        }
        self.b
            .terminate_rows(InstructionKindData::Switch(payload), &rows)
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
impl Session {
    pub fn snapshot(&self) -> IrResult<String> {
        self.module.core_ref().require_coherent()?;
        let m = self.module.capability_ref();
        let mut state = format!(
            "{:?} {:?} {}",
            self.module.core_ref().mixed_clock(),
            self.state,
            self.module
        );
        for &id in &self.state.block_order {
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
