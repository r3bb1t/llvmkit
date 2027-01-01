//! Restricted external adapter over the actual graph. Keeps the SsaState private.
use super::laws::{Adapter, Policy};
use llvmkit_ir::{
    ConstantFolder, DynBrand as B, IntDyn, IntPredicate, IntValue, IntValueId, IntVariable,
    IrBuilder, IrError, IrResult, IrStruct, Linkage, Module, PositionedAtEnd, SpaceDyn, SsaBlock,
    SsaBuilder, SsaState, TypedFunctionId, TypedPointerValueId,
};
use std::marker::PhantomData;

type Id = IntValueId<i32, B>;
type Wide = IntValueId<IntDyn, B>;
type Point = SsaBlock<i32, B>;
type Block<'m> = IrBuilder<'m, 'm, B, ConstantFolder, PositionedAtEnd, i32>;

#[derive(IrStruct)]
#[allow(dead_code)]
struct Line {
    amount: i32,
}
#[derive(IrStruct)]
#[allow(dead_code)]
struct Record {
    tag: i32,
    line: Line,
}

pub struct Program {
    graph: Module<B>,
    fun: TypedFunctionId<i32, (i32,), B>,
    state: SsaState<B>,
    rate: IntVariable<i32, B>,
    entry: Point,
    late: Point,
    join: Point,
    bill: Point,
    slot: TypedPointerValueId<i32, SpaceDyn, B>,
    temporary: Id,
    // Current price on the direct edge. It cannot certify the eventual PHI.
    seen: Observation,
    // Evidence retained across loans. This can only name the settled rate.
    open_return: Option<Settled>,
}

// These are observations of the prefix. Never an input to a library rewrite.
pub struct Observation {
    first: Id,
}
impl Observation {
    pub fn first_incoming(&self) -> Id {
        self.first
    }
}
pub struct FirstLine(Id);
pub struct SecondLine(Id);

// A full, initialized packet. No independent substitution of either endpoint.
pub struct Batch {
    at: Point,
    current: Wide,
    step: Wide,
}

impl Batch {
    fn check(&self, b: &Block<'_>, point: Point) -> IrResult<()> {
        b.resolve(self.current)?;
        b.resolve(self.step)?;
        if self.at.id() != point.id() {
            return Err(IrError::SsaForeignBlock);
        }
        Ok(())
    }
}

type Invariant<'q> = PhantomData<fn(&'q ()) -> &'q ()>;
#[derive(Clone, Copy)]
pub struct Word<'q>(Wide, Invariant<'q>);
pub struct Emitter<'q, 's, 'm> {
    block: &'s Block<'m>,
    batch: &'s mut Batch,
    stamp: Invariant<'q>,
}
impl<'q> Emitter<'q, '_, '_> {
    pub fn delta(&self) -> Word<'q> {
        Word(self.batch.step, self.stamp)
    }

    // One callback-free update. If user code unwinds afterwards the next
    // visit sees the exact prefix. No promise about interruption inside LLVMKit.
    pub fn add(&mut self, step: Word<'q>) -> IrResult<()> {
        let result = self.block.int_add(self.batch.current, step.0, "charge")?;
        self.batch.current = result;
        Ok(())
    }
}

// Single-path emission with an open upstream predecessor set.
impl Program {
    pub fn start() -> IrResult<Self> {
        let mut graph = Module::dynamic("billing")?;
        let mut key = graph.layout_token();
        let m = key.module();
        let fun = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
        let peer = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("peer", Linkage::External)?;
        let (foreign_arg,) = m.resolve(peer)?.params();
        let entry = m.resolve(peer)?.append_basic_block(&mut key, "entry")?;
        IrBuilder::at_end(&mut key, entry)?.ret(foreign_arg)?;
        let f = m.resolve(fun)?;
        let (argc,) = f.params();
        let row = key.types().get_or_insert_struct_of::<Record>()?;
        let mut state = SsaState::for_function(m, f.as_function())?;
        let mut b = SsaBuilder::for_function(&mut key, f.as_function(), &mut state)?;
        let entry = b.create_block("entry")?;
        let late = b.create_block("discount")?;
        let join = b.create_block("prices")?;
        let bill = b.create_block("bill")?;
        let rate = b.declare_int_var::<i32, _>("rate");
        b.switch_to_block(entry)?;
        let before = format!("{m}");
        assert!(b.def_int_var(rate, foreign_arg).is_err());
        assert_eq!(format!("{m}"), before);
        let out = b.ins()?;
        let first = out.int_add::<i32, _, _, _>(40i32, 2i32, "folded_price")?;
        let index = out.int_and::<i32, _, _, _>(argc, 3i32, "index")?;
        // Sequential alloca of four records. Bind the very schema used
        // for the allocation. This is not a Rust [Record; 4] marker.
        let rows = out.array_alloca(row.as_type(), m.i32_type().const_int(4).as_dyn(), "rows")?;
        let record = out.element_gep(m.resolve(rows)?.with_pointee::<Record>(), index, "row")?;
        let line = out.field_gep(record.id(), RecordFields::LINE, "line")?;
        let slot = out.field_gep(line.id(), LineFields::AMOUNT, "amount")?.id();
        let direct = out.int_cmp::<i32, _, _, _>(IntPredicate::Eq, argc, 1i32, "direct")?;
        b.def_int_var(rate, first)?;
        b.cond_br(direct, join, late)?;
        b.seal_block(late)?;
        b.switch_to_block(join)?;
        b.br(bill)?;
        b.seal_block(bill)?;
        b.switch_to_block(bill)?;
        let temporary = b.use_int_var(rate)?.id();
        assert_ne!(temporary, first);
        drop(b);
        Ok(Self {
            graph,
            fun,
            state,
            rate,
            entry,
            late,
            join,
            bill,
            slot,
            temporary,
            seen: Observation { first },
            open_return: None,
        })
    }

    pub fn observe(&self) -> &Observation {
        &self.seen
    }

    pub fn first_line(&mut self, policy: impl Policy) -> IrResult<FirstLine> {
        let mut key = self.graph.layout_token();
        let m = key.module();
        let f = m.resolve(self.fun)?.as_function();
        let adapter = Adapter::new(m, policy)?;
        let mut b = SsaBuilder::with_folder_for_function(&mut key, f, &mut self.state, adapter)?;
        b.switch_to_block(self.bill)?;
        let source = b.use_int_var(self.rate)?.id();
        let out = b.ins()?;
        let price = out.int_add(source, 0i32, "identity")?;
        // If a nonzero RHS is declined the actual addition must survive.
        out.int_add(price, 1i32, "first_line").map(FirstLine)
    }

    pub fn begin(
        &mut self,
        first_line: &FirstLine,
        left_bits: u32,
        right_bits: u32,
    ) -> IrResult<Batch> {
        let mut key = self.graph.layout_token();
        let m = key.module();
        let f = m.resolve(self.fun)?;
        let (argc,) = f.params();
        let mut b = SsaBuilder::for_function(&mut key, f.as_function(), &mut self.state)?;
        b.switch_to_block(self.bill)?;
        let lhs = m.custom_width_int_type(left_bits)?;
        let rhs = m.custom_width_int_type(right_bits)?;
        if lhs != rhs {
            return Err(IrError::OperandWidthMismatch {
                lhs: lhs.bit_width(),
                rhs: rhs.bit_width(),
            });
        }
        if lhs.bit_width() <= 32 {
            return Err(IrError::OperandWidthMismatch {
                lhs: 32,
                rhs: lhs.bit_width(),
            });
        }
        let out = b.ins()?;
        out.typed_store(first_line.0, self.slot)?;
        let base = out.typed_load(self.slot, "base")?.erase_nominal();
        let left = out.zext_dyn(base.as_dyn(), lhs, "wide_base")?;
        let right = out.zext_dyn(argc.as_dyn(), rhs, "wide_step")?;
        Ok(Batch {
            at: self.bill,
            current: left,
            step: right,
        })
    }

    pub fn visit<R>(
        &mut self,
        batch: &mut Batch,
        f: impl for<'q> FnOnce(&mut Emitter<'q, '_, '_>) -> IrResult<R>,
    ) -> IrResult<R> {
        let mut key = self.graph.layout_token();
        let m = key.module();
        let mut b = SsaBuilder::for_function(
            &mut key,
            m.resolve(self.fun)?.as_function(),
            &mut self.state,
        )?;
        b.switch_to_block(self.bill)?;
        let block = b.ins()?;
        batch.check(block, self.bill)?;
        f(&mut Emitter {
            block,
            batch,
            stamp: PhantomData,
        })
    }

    pub fn snapshot(&self) -> String {
        format!("{}", self.graph)
    }

    pub fn close_inputs(&mut self, late_rate: i32) -> IrResult<Closed<'_>> {
        let mut key = self.graph.layout_token();
        let m = key.module();
        let mut b = SsaBuilder::for_function(
            &mut key,
            m.resolve(self.fun)?.as_function(),
            &mut self.state,
        )?;
        b.switch_to_block(self.late)?;
        b.def_int_var(self.rate, late_rate)?;
        b.br(self.join)?;
        b.seal_block(self.join)?;
        b.switch_to_block(self.bill)?;
        let settled = b.use_int_var(self.rate)?.id();
        let folded = settled == self.seen.first;
        assert_eq!(folded, m.try_view(self.temporary).is_none());
        if !folded {
            assert_eq!(self.temporary, settled);
            // Compatibility conversion is confined to this assertion.
            let node = llvmkit_ir::InstructionView::try_from(m.resolve(settled)?.as_erased())?;
            let mut incoming = precision::edges(node.classify())?;
            for (index, predecessor) in [self.entry, self.late].into_iter().enumerate() {
                let edge = incoming.next().unwrap();
                assert_eq!(
                    edge.role(),
                    llvmkit_ir::OperandRole::PhiIncoming {
                        index,
                        predecessor: predecessor.id().as_dyn(),
                    }
                );
            }
            assert!(incoming.next().is_none());
        }
        drop(b);
        let rate = Settled(settled);
        self.open_return = Some(rate);
        Ok(Closed { owner: self, rate })
    }

    pub fn resume_return(&mut self) -> Option<Closed<'_>> {
        let rate = self.open_return?;
        Some(Closed { owner: self, rate })
    }

    pub fn verified(mut self) -> IrResult<String> {
        let mut key = self.graph.layout_token();
        let m = key.module();
        SsaBuilder::for_function(
            &mut key,
            m.resolve(self.fun)?.as_function(),
            &mut self.state,
        )?
        .finish()?;
        Ok(self.graph.verify()?.to_string())
    }
}

// This exact acyclic grammar has no other predecessors and its sources
// are constants. Closed is not general proof of semantic constancy.
#[derive(Clone, Copy)]
pub struct Settled(Id);
pub struct Closed<'a> {
    owner: &'a mut Program,
    rate: Settled,
}
impl Closed<'_> {
    pub fn second_line(&mut self) -> IrResult<SecondLine> {
        let owner = &mut self.owner;
        let mut key = owner.graph.layout_token();
        let m = key.module();
        let mut b = SsaBuilder::for_function(
            &mut key,
            m.resolve(owner.fun)?.as_function(),
            &mut owner.state,
        )?;
        b.switch_to_block(owner.bill)?;
        let out = b.ins()?;
        let n = out.insert_block().instruction_count()?;
        let line = out.int_add(self.rate.0, 1i32, "second_line")?;
        assert_eq!(
            out.insert_block().instruction_count()?,
            n + usize::from(self.rate.0 != owner.seen.first)
        );
        Ok(SecondLine(line))
    }
    pub fn ret(self, batch: &Batch, second: SecondLine) -> IrResult<()> {
        let owner = self.owner;
        let mut key = owner.graph.layout_token();
        let m = key.module();
        let mut b = SsaBuilder::for_function(
            &mut key,
            m.resolve(owner.fun)?.as_function(),
            &mut owner.state,
        )?;
        b.switch_to_block(owner.bill)?;
        let out = b.ins()?;
        batch.check(out, owner.bill)?;
        let second = second.0;
        let dst = out.resolve(second)?.ty().as_dyn();
        let cut = out.trunc_dyn(batch.current, dst, "subtotal")?;
        // Compatibility seam. The current backend loses the known i32.
        let subtotal: IntValue<'_, i32, B> = out.resolve(cut)?.try_into()?;
        let sum = out.int_add(subtotal, second, "sum")?;
        out.typed_store(sum, owner.slot)?;
        let result = out.typed_load(owner.slot, "invoice")?.erase_nominal();
        b.ret(result)?;
        owner.open_return = None;
        Ok(())
    }
}
