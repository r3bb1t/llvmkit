//! Package 4: framework-*witnessed* analysis preservation across a reshape.
//!
//! A `ReshapeCfg` pass's preservation floor is `none()` — it may rewrite the
//! CFG, so by default every analysis is evicted. Package 4 lets the driver add
//! back exactly the analyses it *watches* repair: the reshape mutator records
//! its edits as `CfgUpdate`s, and at `done()` the driver offers them to each
//! cached CFG-incremental analysis. The dominator tree repairs
//! (correct-by-recompute) and is kept — refreshed to the edited CFG — rather
//! than thrown away. No author ever *claims* the preservation.

use llvmkit_ir::{
    Analyses, BlockId, DominatorTree, DominatorTreeAnalysis, Dyn, FnCx, FnReport, FunctionPass,
    IntPredicate, IntValue, IntValueId, IrBuilder, IrError, IrResult, LayoutToken, Linkage,
    ModuleBrand, ReshapeCfg, UniqueBrand, ValueId, module_new, run_function_pass,
};

/// A `ReshapeCfg` pass that requires the dominator tree and splits the entry
/// block before its terminator — a genuine CFG edit that records `CfgUpdate`s.
struct SplitEntryPass;

impl<B: ModuleBrand> FunctionPass<B> for SplitEntryPass {
    type Access = ReshapeCfg;
    type Requires = (DominatorTreeAnalysis,);
    const NAME: &'static str = "split-entry";

    fn run<'m, 'ctx>(
        &mut self,
        cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, (DominatorTreeAnalysis,)>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut reshape = cx.mutate();
        let entry = reshape
            .function()
            .entry_block()
            .expect("coherent function body")
            .expect("definition has an entry block");
        // Split at the terminator: `br next` (and the only edge into `next`)
        // moves into `entry.split`, and `entry` gains a branch to it, so
        // `entry.split` becomes `next`'s immediate dominator.
        let terminator = entry
            .instructions()?
            .last()
            .expect("entry has a terminator");
        reshape.split_block(entry.id(), &terminator, "entry.split")?;
        Ok(reshape.done())
    }
}

/// After a `ReshapeCfg` pass whose floor is `none()`, the dominator tree is
/// nonetheless still cached — the driver *witnessed* it repair via the recorded
/// `CfgUpdate`s and kept it — and the kept tree is the REPAIRED one (it reflects
/// the edit: `entry.split`, which the edit created, dominates `next`), not a
/// stale survivor.
#[test]
fn reshape_pass_preserves_and_repairs_dominator_tree() -> Result<(), IrError> {
    let mut module = module_new!("witnessed-preservation")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let next = m.resolve(f)?.append_basic_block(&mut key, "next")?;
    let next_label = next.id();

    // entry: br next    next: ret 0
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.br(next.id())?;
    let b2 = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(next)?;
    b2.ret(i32_ty.const_int(0_u32))?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();

    // Run the reshape pass. It prefetches the dominator tree (while `next` is
    // reachable), splits the entry, and reports the ReshapeCfg floor + its
    // edit log.
    let mut unverified = run_function_pass(SplitEntryPass, verified, f, &mut analyses)?;

    // The dominator tree survived the reshape — witnessed-preserved, not
    // evicted by the `none()` floor. The view is re-minted against the
    // module the run produced; the pre-run token has been moved away.
    let layout = unverified.layout_token();
    let f_view = layout.module().resolve(f)?;
    let cached: Option<&DominatorTree> = analyses
        .function_manager()
        .cached_result::<DominatorTreeAnalysis, _>(layout.analysis_read(), f_view);
    let dt = cached.expect("dominator tree was witnessed-preserved across the reshape");

    // And the kept tree is the REPAIRED one: it reflects the edited CFG, in
    // which `entry.split` dominates `next`. A stale survivor has never seen
    // `entry.split`.
    let split = f_view
        .basic_blocks()
        .expect("coherent function body")
        .find(|block| block.name().as_deref() == Some("entry.split"))
        .expect("the pass created entry.split")
        .id();
    assert!(dt.dominates_block(split, next_label));
    Ok(())
}

/// llvmkit-specific replay check for llvm/include/llvm/IR/PassManagerImpl.h,
/// PassManager::run and AnalysisManager::invalidate. A body-only report
/// retained from another pass cannot preserve old block dominance after a split.
#[test]
fn a_saved_patch_report_cannot_preserve_a_reshaped_cfg() -> IrResult<()> {
    use llvmkit_ir::{
        Dominators, DynBrand, Module, ModuleEditor, ModuleView, NoFolder, for_each_function,
        function_pipeline, inspect_function, inspect_then_rewrite, module_pipeline,
    };
    use std::cell::Cell;

    struct Replay<'a>(&'a Cell<Option<FnReport<DynBrand>>>);

    impl FunctionPass<DynBrand> for Replay<'_> {
        type Access = ReshapeCfg;
        type Requires = (DominatorTreeAnalysis,);
        const NAME: &'static str = "replay";

        fn run<'m, 'ctx>(
            &mut self,
            cx: FnCx<'m, '_, 'ctx, DynBrand, ReshapeCfg, Self::Requires>,
        ) -> IrResult<FnReport<DynBrand>>
        where
            'ctx: 'm,
            Self: 'ctx,
        {
            SplitEntryPass.run(cx)?;
            Ok(self.0.take().expect("saved body report"))
        }
    }

    let mut module = Module::dynamic("stale-report")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.function_type_no_parameters(ir.i32_type())?;
    let f = layout
        .globals()
        .add_function_dyn("f", ty, Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::with_folder(&mut layout, NoFolder).try_position_at_end(entry)?;
    let _ = builder.int_add::<i32, _, _, _>(1i32, 2i32, "dead")?;
    builder.ret(ir.i32_type().const_zero())?;

    let saved = Cell::new(None);
    let save = inspect_then_rewrite(
        |_: ModuleView<'_, DynBrand>| Some(()),
        |editor: &mut ModuleEditor<'_, DynBrand>, ()| {
            let mut cursor = editor.patch_functions()?;
            let mut patch = cursor.step()?.expect("definition");
            let dead = patch.body_instructions()?.next().expect("unused add");
            patch.erase(&dead)?;
            saved.set(Some(patch.done()));
            Ok(())
        },
    );
    let check = inspect_function(|tree: Dominators<'_, DynBrand>| {
        let split = tree
            .function()
            .basic_blocks()
            .expect("coherent function body")
            .find(|block| block.name().as_deref() == Some("entry.split"))
            .expect("the reshape was published");
        assert!(tree.result().is_reachable_from_entry(split));
    });
    let functions = for_each_function(function_pipeline((Replay(&saved), check)));
    let mut pipeline = module_pipeline((save, functions));
    pipeline
        .run(module.verify()?, &mut Analyses::new())?
        .verify()?;
    Ok(())
}

/// Package 4 / phi-guarantees wave 1, task 1: `split_block` must carry its own
/// phi maintenance — the live bug this test exists to kill.
///
/// `split_block` fires on `entry`, whose old terminator's successors (`[merge]`)
/// are what the phi rewrite must reach. The pass splits at the terminator
/// itself (same split point as `split_block_records_edge_decomposition` in
/// `pass_context.rs`'s in-crate tests): `entry` keeps the `add`, its
/// `br %merge` moves into `entry.split`, and `entry` gains `br %entry.split` —
/// the shape `BasicBlock::splitBasicBlock` (`lib/IR/BasicBlock.cpp`) leaves.
///
/// Without the phi rewrite, `merge`'s phi still names `entry` (no longer a
/// predecessor — only `entry.split` is), so `verify()` fails with
/// `PhiPredecessorMismatch` ("phi incoming block %entry is not a predecessor").
/// With it (`New->replaceSuccessorsPhiUsesWith(this, New)`), the phi names
/// `entry.split` and the module re-verifies clean.
#[test]
fn split_block_rewrites_successor_phi_incoming() -> Result<(), IrError> {
    let mut module = module_new!("split-phi")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    // `Dyn`-marked throughout so every block/label the pass-context API
    // hands back (always `Dyn`) matches the builder's return marker without
    // a widening conversion (there isn't one — see `IntoBasicBlockLabel`).
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    // merge(%p: i32): the phi `[ %x, %entry ]` is authored as a block
    // parameter (head-phi), seeded by `entry` branching to `merge(%x)`.
    let (merge, merge_params) = IrBuilder::new(&mut key).append_block_with_params(
        m.resolve(f)?,
        &[i32_ty.as_type()],
        "merge",
    )?;
    let merge_label = merge.id();

    // entry: %x = add %a, 1 ; br %merge(%x)
    let b = IrBuilder::new(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let x = b.int_add(a, 1_i32, "x")?;
    b.br_with_args(merge_label, &[m.resolve(x)?.as_erased()])?;

    // merge: ret %p (the head-phi param carrying the branch argument).
    let b2 = IrBuilder::new(&mut key).position_at_end(merge)?;
    let p: IntValue<'_, i32, _> = merge_params[0].try_into()?;
    b2.ret(p)?;

    /// Splits `entry` at its terminator.
    struct SplitAtTerminator;

    impl<B: ModuleBrand> FunctionPass<B> for SplitAtTerminator {
        type Access = ReshapeCfg;
        type Requires = ();
        const NAME: &'static str = "split-at-terminator";

        fn run<'m, 'ctx>(
            &mut self,
            cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, ()>,
        ) -> IrResult<FnReport<B>>
        where
            'ctx: 'm,
            Self: 'ctx,
        {
            let mut reshape = cx.mutate();
            let entry = reshape
                .function()
                .entry_block()
                .expect("coherent function body")
                .expect("definition has an entry block");
            let terminator = entry
                .instructions()?
                .last()
                .expect("entry is terminated by the br");
            reshape.split_block(entry.id(), &terminator, "entry.split")?;
            Ok(reshape.done())
        }
    }

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let out = run_function_pass(SplitAtTerminator, verified, f, &mut analyses)?;

    // THE assertion: the output must re-verify. Without the phi rewrite the
    // verifier fails: "phi incoming block %entry is not a predecessor".
    let reverified = out.verify().expect("split output must stay coherent");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("[ %x, %\"entry.split\" ]") || printed.contains("[ %x, %entry.split ]"),
        "phi incoming must name the new block, got:\n{printed}"
    );
    Ok(())
}

/// `FnReshape::split_block` forwards to `BasicBlock::split_at`, so a pass gets
/// the same guarantee: a split point from another block is refused, and the
/// function is left exactly as it was — no empty `entry.split` block.
///
/// No upstream counterpart: `BasicBlock::splitBasicBlock`
/// (`lib/IR/BasicBlock.cpp`) takes the split point as an iterator into the
/// block's own instruction list, so it has no error path for a split point
/// from another block. `split_at` used to append the new block before
/// looking for the split point, so a pass received the error and the module
/// it handed back kept a stray empty block.
#[test]
fn split_block_refuses_an_instruction_of_another_block_without_mutating() -> Result<(), IrError> {
    /// Splits `entry` at `next`'s terminator — an instruction of another
    /// block — and records the error `split_block` returned, if any.
    struct SplitAtForeignInstruction<'s> {
        refusal: &'s mut Option<IrError>,
    }

    impl<'s, B: ModuleBrand> FunctionPass<B> for SplitAtForeignInstruction<'s> {
        type Access = ReshapeCfg;
        type Requires = ();
        const NAME: &'static str = "split-at-foreign-instruction";

        fn run<'m, 'ctx>(
            &mut self,
            cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, ()>,
        ) -> IrResult<FnReport<B>>
        where
            'ctx: 'm,
            Self: 'ctx,
        {
            let mut reshape = cx.mutate();
            let mut blocks = reshape
                .function()
                .basic_blocks()
                .expect("coherent function body");
            let entry = blocks.next().expect("entry was appended first");
            let next = blocks.next().expect("next was appended second");
            let foreign = next
                .instructions()?
                .last()
                .expect("next is terminated by the ret");
            *self.refusal = reshape
                .split_block(entry.id(), &foreign, "entry.split")
                .err();
            Ok(reshape.done())
        }
    }

    let mut module = module_new!("split-block-foreign-block")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let next = m.resolve(f)?.append_basic_block(&mut key, "next")?;

    // entry: br next    next: ret 0
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.br(next.id())?;
    let b2 = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(next)?;
    b2.ret(i32_ty.const_int(0_u32))?;

    let verified = module.verify()?;
    let printed_before = format!("{verified}");
    let mut refusal = None;
    let mut analyses = Analyses::new();
    let pass = SplitAtForeignInstruction {
        refusal: &mut refusal,
    };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;
    // The analysis manager keeps the pass's region alive until it is
    // dropped; drop it so `refusal` can be read.
    drop(analyses);

    assert!(
        matches!(
            refusal,
            Some(IrError::Block(llvmkit_ir::BlockError::SplitPointNotInBlock))
        ),
        "split_block must refuse a split point outside the block"
    );
    assert_eq!(
        format!("{out}"),
        printed_before,
        "a refused split must not mutate the module"
    );
    Ok(())
}

/// A `ReshapeCfg` pass that inserts a single phi into the merge block named
/// `merge_name`, with the pre-computed `incomings` of type `ty`. It requires the
/// dominator tree, because `FnReshape::insert_phi` witnesses every incoming
/// value's dominance over its edge through `analysis_repaired` before creating
/// the phi. The incomings/labels are stashed at build time (arena ids are stable
/// across `verify()`).
struct InsertMergePhi<B: ModuleBrand> {
    merge_name: &'static str,
    incomings: Vec<(ValueId<B>, BlockId<Dyn, B>)>,
}

// The phi's `Type` is re-derived from an incoming *inside* `run`, not stashed in
// a field: a `Type` borrows the module token, and the driver moves that token
// (every typestate transition is a move), so a stashed one would outlive its
// storage. Ids survive the move; handles are re-minted on the far side.
impl<B: ModuleBrand> FunctionPass<B> for InsertMergePhi<B> {
    type Access = ReshapeCfg;
    type Requires = (DominatorTreeAnalysis,);
    const NAME: &'static str = "insert-merge-phi";

    fn run<'m, 'ctx>(
        &mut self,
        cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, (DominatorTreeAnalysis,)>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut reshape = cx.mutate();
        let merge = reshape
            .function()
            .basic_blocks()
            .expect("coherent function body")
            .find(|bb| bb.name().as_deref() == Some(self.merge_name))
            .expect("merge block is present");
        let (first, _) = self.incomings[0];
        let ty = reshape.module().resolve(first)?.ty();
        reshape.insert_phi_dyn(merge.id(), ty, &self.incomings)?;
        Ok(reshape.done())
    }
}

/// The function id, plus the `left`/`right` arm value and block ids, returned
/// by [`build_diamond`].
type DiamondBuild<B> = IrResult<(
    llvmkit_ir::FunctionId<Dyn, B>,
    ValueId<B>,
    BlockId<Dyn, B>,
    ValueId<B>,
    BlockId<Dyn, B>,
)>;

/// Build a verifying diamond `entry -> {left, right} -> merge` returning `i32`.
/// `left` defines `%lv = add %a, 10`, `right` defines `%rv = add %a, 20`, and
/// `merge` initially just `ret 0` (no phi yet — a pass inserts one). Returns the
/// function plus the two arm values and the two arm labels the pass will feed as
/// phi incomings.
fn build_diamond<'ctx, B: UniqueBrand + 'ctx>(key: &mut LayoutToken<'ctx, B>) -> DiamondBuild<B> {
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m
        .function_type(i32_ty, [i32_ty.as_type()])
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "entry")
        .expect("append block");
    let left = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "left")
        .expect("append block");
    let right = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "right")
        .expect("append block");
    let merge = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "merge")
        .expect("append block");
    // The arm labels are `Dyn` for the `insert_phi` incoming slice (whose pred
    // labels are `Dyn`); the diamond's return marker is `Dyn` too, so the
    // conversion is an identity re-tag rather than an erasure.
    let left_label = left.id();
    let right_label = right.id();

    // entry: br (%a == 0) ? left : right
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(entry)
        .expect("open block");
    let a: IntValue<'_, i32, _> = m.resolve(f).expect("live ID").param(0)?.try_into()?;
    let cond = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "c")?;
    b.cond_br(cond, &left, &right)?;

    // left: %lv = add %a, 10 ; br merge
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(left)
        .expect("open block");
    let a: IntValue<'_, i32, _> = m.resolve(f).expect("live ID").param(0)?.try_into()?;
    let lv = b.int_add(a, 10_i32, "lv")?;
    b.br(merge.id())?;

    // right: %rv = add %a, 20 ; br merge
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(right)
        .expect("open block");
    let a: IntValue<'_, i32, _> = m.resolve(f).expect("live ID").param(0)?.try_into()?;
    let rv = b.int_add(a, 20_i32, "rv")?;
    b.br(merge.id())?;

    // merge: ret 0   (no phi yet — the pass inserts one)
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(merge)
        .expect("open block");
    b.ret(i32_ty.const_int(0_u32))?;

    Ok((
        f,
        m.resolve(lv).expect("live ID").as_erased().id(),
        left_label,
        m.resolve(rv).expect("live ID").as_erased().id(),
        right_label,
    ))
}

/// POSITIVE: a `ReshapeCfg` pass inserts a phi into a 2-predecessor merge block
/// with two valid, dominating incomings (each arm's value defined in the arm it
/// flows from, which trivially dominates its own edge). The pass succeeds, the
/// output re-verifies, and the phi prints with both incomings.
#[test]
fn insert_phi_into_merge_block_verifies() -> Result<(), IrError> {
    let mut module = module_new!("insert-phi-merge")?;
    let mut key = module.layout_token();
    let (f, lv, left_label, rv, right_label) = build_diamond(&mut key)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = InsertMergePhi {
        merge_name: "merge",
        incomings: vec![(lv, left_label), (rv, right_label)],
    };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;

    // The inserted phi keeps the module coherent: merge's two predecessors
    // {left, right} match the phi's two incomings, and both values dominate
    // their edges.
    let reverified = out.verify().expect("inserted phi must be coherent");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("[ %lv, %left ]"),
        "phi must carry the left incoming, got:\n{printed}"
    );
    assert!(
        printed.contains("[ %rv, %right ]"),
        "phi must carry the right incoming, got:\n{printed}"
    );
    Ok(())
}

/// A `ReshapeCfg` pass that inserts a **typed** phi through the `insert_phi`
/// twin: the incomings are `IntValue<i32>` handles, so the result binding below
/// is inferred as `IntValue<i32>` (not an erased `Value`) — the whole point of
/// the twin. Using the result as an `IntValue<i32>` compiles only because the
/// method hands back the marker it was fed. Mirrors `InsertMergePhi`.
struct InsertMergePhiTyped<B: ModuleBrand> {
    merge_name: &'static str,
    incomings: Vec<(IntValueId<i32, B>, BlockId<Dyn, B>)>,
}

impl<B: ModuleBrand> FunctionPass<B> for InsertMergePhiTyped<B> {
    type Access = ReshapeCfg;
    type Requires = (DominatorTreeAnalysis,);
    const NAME: &'static str = "insert-merge-phi-typed";

    fn run<'m, 'ctx>(
        &mut self,
        cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, (DominatorTreeAnalysis,)>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut reshape = cx.mutate();
        let merge = reshape
            .function()
            .basic_blocks()
            .expect("coherent function body")
            .find(|bb| bb.name().as_deref() == Some(self.merge_name))
            .expect("merge block is present");
        let phi: IntValueId<i32, B> = reshape.insert_phi(merge.id(), &self.incomings)?;
        // The id is typed: viewing it yields the width-marked handle directly,
        // so reading its type needs no narrowing.
        let _typed_ty: llvmkit_ir::IntType<'_, i32, B, llvmkit_ir::ReadOnly> =
            reshape.module().resolve(phi)?.ty();
        Ok(reshape.done())
    }
}

/// POSITIVE (typed twin): the same diamond as `insert_phi_into_merge_block_verifies`,
/// but the phi is inserted through the typed `insert_phi` from `IntValue<i32>`
/// incomings. It derives the phi type from the incomings (no restated `Type`),
/// hands back an `IntValue<i32>`, and the output re-verifies with both incomings.
#[test]
fn insert_phi_typed_into_merge_block_verifies() -> Result<(), IrError> {
    let mut module = module_new!("insert-phi-typed-merge")?;
    let mut key = module.layout_token();
    let m = key.module();
    let (f, lv, left_label, rv, right_label) = build_diamond(&mut key)?;
    // Narrow the arm value ids to the typed ids the twin takes. Erased ->
    // typed stays a *spelled* narrowing (the no-silent-erasure law), here
    // through `try_view` + `.id()`.
    let lv: IntValue<'_, i32, _> = m.resolve(lv)?.try_into()?;
    let rv: IntValue<'_, i32, _> = m.resolve(rv)?.try_into()?;
    let (lv, rv) = (lv.id(), rv.id());

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = InsertMergePhiTyped {
        merge_name: "merge",
        incomings: vec![(lv, left_label), (rv, right_label)],
    };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;

    let reverified = out.verify().expect("inserted typed phi must be coherent");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("[ %lv, %left ]"),
        "typed phi must carry the left incoming, got:\n{printed}"
    );
    assert!(
        printed.contains("[ %rv, %right ]"),
        "typed phi must carry the right incoming, got:\n{printed}"
    );
    Ok(())
}

/// NEGATIVE (empty): the typed `insert_phi` needs at least one incoming to derive
/// the result type. Fed none, it errors with `CfgEditError::PhiWithoutIncoming` (and points to
/// `insert_phi_dyn` for the zero-incoming case) rather than reaching the CFG
/// checks.
#[test]
fn insert_phi_typed_rejects_empty_incomings() -> Result<(), IrError> {
    let mut module = module_new!("insert-phi-typed-empty")?;
    let mut key = module.layout_token();
    let (f, _lv, _left, _rv, _right) = build_diamond(&mut key)?;
    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = InsertMergePhiTyped {
        merge_name: "merge",
        incomings: Vec::new(),
    };
    let err = run_function_pass(pass, verified, f, &mut analyses)
        .expect_err("typed insert_phi must reject empty incomings");
    assert_eq!(
        err,
        IrError::from(llvmkit_ir::CfgEditError::PhiWithoutIncoming)
    );
    Ok(())
}

/// NEGATIVE (dominance): a `ReshapeCfg` pass tries to insert a phi whose incoming
/// value does NOT dominate its edge — `%lv` (defined in `left`) fed down the
/// `right` edge, and `left` does not dominate `right` in the diamond. The
/// completeness/type checks pass (both blocks are real predecessors, types
/// match), so this genuinely reaches the dominance witness, which rejects it.
#[test]
fn insert_phi_rejects_non_dominating_incoming() -> Result<(), IrError> {
    let mut module = module_new!("insert-phi-nondom")?;
    let mut key = module.layout_token();
    let (f, lv, left_label, _rv, right_label) = build_diamond(&mut key)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    // Feed %lv (defined in `left`) down BOTH edges. The `right` edge names a
    // value that does not dominate `right` -> the dominance witness fails.
    let pass = InsertMergePhi {
        merge_name: "merge",
        incomings: vec![(lv, left_label), (lv, right_label)],
    };
    let err = run_function_pass(pass, verified, f, &mut analyses)
        .expect_err("insert_phi must reject a non-dominating incoming");
    assert!(
        matches!(err, IrError::PhiIncomingNotDominating { .. }),
        "expected PhiIncomingNotDominating, got: {err:?}"
    );
    Ok(())
}

/// NEGATIVE (completeness): a `ReshapeCfg` pass inserts a phi with fewer
/// incomings than the merge block's predecessors — one incoming for the
/// 2-predecessor `merge`. The shared coherence check rejects the incomplete
/// phi before it is created (the count-mismatch arm, which the dominance
/// negative does not exercise).
#[test]
fn insert_phi_rejects_incomplete_incomings() -> Result<(), IrError> {
    let mut module = module_new!("insert-phi-incomplete")?;
    let mut key = module.layout_token();
    let (f, lv, left_label, _rv, _right_label) = build_diamond(&mut key)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    // Only one incoming for merge's two predecessors {left, right}.
    let pass = InsertMergePhi {
        merge_name: "merge",
        incomings: vec![(lv, left_label)],
    };
    let err = run_function_pass(pass, verified, f, &mut analyses)
        .expect_err("insert_phi must reject an incomplete incoming set");
    // Assert on the rendered message rather than the exact variant so the
    // test survives a future refinement of the coherence-error mapping.
    let msg = err.to_string();
    assert!(
        msg.contains("predecessor"),
        "expected an incomplete-phi coherence error mentioning predecessors, got: {err:?}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Typed terminator edge edits — `edit_switch`/`edit_cond_br`/`edit_br` narrows
// whose `redirect_*`/`remove_*` ops mechanically maintain successor phis.
//
// These ops perform terminator surgery on a `switch` (whose case list and
// default live behind interior mutability) and mechanically maintain the
// successor phis of every block they touch — the same "the op carries its own
// phi maintenance" contract as wave-1 `split_block`. Since `BranchInstData.kind`
// became interior-mutable, `br`/`cond_br` are edited too: `redirect_then`/
// `redirect` retarget a `cond_br`/`br` successor and `remove_then`/`remove_else`
// collapse a `cond_br` to a `br` (the `br`/`cond_br` tests are at the bottom of
// this file).
// ---------------------------------------------------------------------------

/// A `ReshapeCfg` pass that calls
/// `edit_switch(from.id())?.redirect_successor(old_to, new_to, ..)`, retargeting
/// the `from_name` block's case edge from `old_to` to `new_to` and seeding
/// `new_to`'s leading phis with the stashed `phi_values`.
struct RedirectSwitchCase<B: ModuleBrand> {
    from_name: &'static str,
    old_to: BlockId<Dyn, B>,
    new_to: BlockId<Dyn, B>,
    phi_values: Vec<ValueId<B>>,
}

impl<B: ModuleBrand> FunctionPass<B> for RedirectSwitchCase<B> {
    type Access = ReshapeCfg;
    type Requires = ();
    const NAME: &'static str = "redirect-switch-case";

    fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, ()>) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut reshape = cx.mutate();
        let from = reshape
            .function()
            .basic_blocks()
            .expect("coherent function body")
            .find(|bb| bb.name().as_deref() == Some(self.from_name))
            .expect("`from` block is present");
        reshape.edit_switch(from.id())?.redirect_successor(
            self.old_to,
            self.new_to,
            &self.phi_values,
        )?;
        Ok(reshape.done())
    }
}

/// The function id, the `old`/`new` `Dyn` block ids, and the seed value,
/// returned by [`build_switch_redirect`].
type SwitchRedirectBuild<B> = IrResult<(
    llvmkit_ir::FunctionId<Dyn, B>,
    BlockId<Dyn, B>,
    BlockId<Dyn, B>,
    ValueId<B>,
)>;

/// Build a `switch` whose case-0 edge can be redirected, plus a `new` block
/// already carrying a phi, returning the function, the `old`/`new` `Dyn`
/// labels, and a value (`%ev`, defined in `entry`) to seed `new`'s phi.
///
/// ```text
/// entry(a): %ev = add %a, 3
///           switch i32 %a, label %dflt [ i32 0, label %old ]
/// dflt:     %nd = add %a, 5 ; br %new
/// old:      ret 0
/// new:      %np = phi i32 [ %nd, %dflt ] ; ret %np
/// ```
///
/// `redirect_edge(entry, old, new, [%ev])` retargets the case-0 edge onto `new`
/// and adds `[ %ev, %entry ]` to `new`'s phi.
fn build_switch_redirect<'ctx, B: UniqueBrand + 'ctx>(
    key: &mut LayoutToken<'ctx, B>,
) -> SwitchRedirectBuild<B> {
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m
        .function_type(i32_ty, [i32_ty.as_type()])
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "entry")
        .expect("append block");
    let dflt = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "dflt")
        .expect("append block");
    let old = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "old")
        .expect("append block");
    // new(%np: i32): the phi `[ %nd, %dflt ]` is authored as a block parameter
    // (head-phi), seeded by `dflt` branching to `new(%nd)`.
    let (new, new_params) = IrBuilder::new_for::<Dyn>(key).append_block_with_params(
        m.resolve(f).expect("live ID"),
        &[i32_ty.as_type()],
        "new",
    )?;

    let dflt_lbl = dflt.id();
    let old_lbl = old.id();
    let new_lbl = new.id();
    let old_dyn = old_lbl;
    let new_dyn = new_lbl;

    // entry: %ev = add %a, 3 ; switch %a, default %dflt [ 0 -> old ]
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(entry)
        .expect("open block");
    let a: IntValue<'_, i32, _> = m.resolve(f).expect("live ID").param(0)?.try_into()?;
    let ev = b.int_add(a, 3_i32, "ev")?;
    let (_sealed, sw) = b.switch_dyn(a, dflt_lbl, "")?;
    sw.add_case(i32_ty.const_int(0_u32), old_lbl)?.finish();

    // dflt: %nd = add %a, 5 ; br new(%nd)
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(dflt)
        .expect("open block");
    let a: IntValue<'_, i32, _> = m.resolve(f).expect("live ID").param(0)?.try_into()?;
    let nd = b.int_add(a, 5_i32, "nd")?;
    b.br_with_args(new_lbl, &[m.resolve(nd).expect("live ID").as_erased()])?;

    // old: ret 0
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(old)
        .expect("open block");
    b.ret(i32_ty.const_int(0_u32))?;

    // new: ret %np (the head-phi param carrying the dflt branch argument).
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(new)
        .expect("open block");
    let np: IntValue<'_, i32, _> = new_params[0].try_into()?;
    b.ret(np)?;

    Ok((
        f,
        old_dyn,
        new_dyn,
        m.resolve(ev).expect("live ID").as_erased().id(),
    ))
}

/// `redirect_successor` retargets the `entry → old` switch case onto `new` AND
/// adds the supplied, typed value as `new`'s phi incoming from `entry`; the
/// output re-verifies.
#[test]
fn redirect_edge_retargets_and_seeds_new_phi() -> Result<(), IrError> {
    let mut module = module_new!("redirect-edge")?;
    let mut key = module.layout_token();
    let (f, old_dyn, new_dyn, ev) = build_switch_redirect(&mut key)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RedirectSwitchCase {
        from_name: "entry",
        old_to: old_dyn,
        new_to: new_dyn,
        phi_values: vec![ev],
    };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;

    let reverified = out
        .verify()
        .expect("redirect_successor output must re-verify");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("[ %ev, %entry ]"),
        "new's phi must gain the supplied incoming from entry, got:\n{printed}"
    );
    assert!(
        printed.contains("i32 0, label %new"),
        "the switch case must now target new, got:\n{printed}"
    );
    assert!(
        !printed.contains("i32 0, label %old"),
        "the switch case must no longer target old, got:\n{printed}"
    );
    Ok(())
}

/// `redirect_successor` rejects a `phi_values` slice whose length differs from
/// the new target's leading-phi count — witnessed at the call, not at `verify()`.
#[test]
fn redirect_edge_rejects_wrong_arity() -> Result<(), IrError> {
    let mut module = module_new!("redirect-edge-arity")?;
    let mut key = module.layout_token();
    let (f, old_dyn, new_dyn, ev) = build_switch_redirect(&mut key)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    // `new` has one leading phi; supplying two values is a wrong arity.
    let pass = RedirectSwitchCase {
        from_name: "entry",
        old_to: old_dyn,
        new_to: new_dyn,
        phi_values: vec![ev, ev],
    };
    let err = run_function_pass(pass, verified, f, &mut analyses)
        .expect_err("redirect_successor must reject a wrong-arity phi_values");
    assert!(
        matches!(
            err,
            IrError::PhiArgArityMismatch {
                expected: 1,
                got: 2
            }
        ),
        "expected PhiArgArityMismatch {{ expected: 1, got: 2 }}, got: {err:?}"
    );
    Ok(())
}

/// `redirect_successor` rejects a `phi_values` entry whose type differs from its
/// target phi — witnessed at the call, not at `verify()`.
#[test]
fn redirect_edge_rejects_wrong_type() -> Result<(), IrError> {
    let mut module = module_new!("redirect-edge-type")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let (f, old_dyn, new_dyn, _ev) = build_switch_redirect(&mut key)?;
    // `new`'s phi is i32; an i64 constant is the wrong type for it. Taken as
    // an **id** before the move: the constant handle borrows the token.
    let wrong: ValueId<_> = i64_ty.const_int(0_u32).as_erased().id();

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RedirectSwitchCase {
        from_name: "entry",
        old_to: old_dyn,
        new_to: new_dyn,
        phi_values: vec![wrong],
    };
    let err = run_function_pass(pass, verified, f, &mut analyses)
        .expect_err("redirect_successor must reject a mistyped phi_values");
    assert!(
        matches!(err, IrError::TypeMismatch { .. }),
        "expected TypeMismatch, got: {err:?}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// `br` / `cond_br` edge ops. `BranchInstData.kind` is now `RefCell<BranchKind>`,
// so the reshape mutator can retarget a branch successor (`edit_cond_br`/
// `edit_br` → `redirect_then`/`redirect`) or collapse a `cond_br` to a `br`
// (`remove_then`/`remove_else`) through its `&self` token. The removal ops are
// role-named, so which arm is dropped is chosen at the call site rather than
// inferred from a target — that is what makes dropping the sole edge of an
// unconditional `br` (or an `invoke`/`callbr` edge) a *compile* error, since no
// such method exists on `BrEdit`.
// ---------------------------------------------------------------------------

/// A `ReshapeCfg` pass that retargets `from_name`'s `cond_br` then-arm onto
/// `new_to` via `edit_cond_br(from.id())?.redirect_then(&new_to, ..)`, seeding
/// `new_to`'s leading phis with the stashed `phi_values`. Propagates the op's
/// error, so a rejected op surfaces as the pass's error.
struct RedirectCondBrThen<B: ModuleBrand> {
    from_name: &'static str,
    new_to: BlockId<Dyn, B>,
    phi_values: Vec<ValueId<B>>,
}

impl<B: ModuleBrand> FunctionPass<B> for RedirectCondBrThen<B> {
    type Access = ReshapeCfg;
    type Requires = ();
    const NAME: &'static str = "redirect-condbr-then";

    fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, ()>) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut reshape = cx.mutate();
        let from = reshape
            .function()
            .basic_blocks()
            .expect("coherent function body")
            .find(|bb| bb.name().as_deref() == Some(self.from_name))
            .expect("`from` block is present");
        reshape
            .edit_cond_br(from.id())?
            .redirect_then(self.new_to, &self.phi_values)?;
        Ok(reshape.done())
    }
}

/// A `ReshapeCfg` pass that retargets `from_name`'s unconditional `br` onto
/// `new_to` via `edit_br(from.id())?.redirect(&new_to, ..)`, seeding `new_to`'s
/// leading phis with the stashed `phi_values`.
struct RedirectBr<B: ModuleBrand> {
    from_name: &'static str,
    new_to: BlockId<Dyn, B>,
    phi_values: Vec<ValueId<B>>,
}

impl<B: ModuleBrand> FunctionPass<B> for RedirectBr<B> {
    type Access = ReshapeCfg;
    type Requires = ();
    const NAME: &'static str = "redirect-br";

    fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, ()>) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut reshape = cx.mutate();
        let from = reshape
            .function()
            .basic_blocks()
            .expect("coherent function body")
            .find(|bb| bb.name().as_deref() == Some(self.from_name))
            .expect("`from` block is present");
        reshape
            .edit_br(from.id())?
            .redirect(self.new_to, &self.phi_values)?;
        Ok(reshape.done())
    }
}

/// A `ReshapeCfg` pass that removes `from_name`'s `cond_br` else-edge via
/// `edit_cond_br(from.id())?.remove_else()`, collapsing the `cond_br` to a `br` to
/// the surviving then-arm.
struct RemoveCondBrElse {
    from_name: &'static str,
}

impl<B: ModuleBrand> FunctionPass<B> for RemoveCondBrElse {
    type Access = ReshapeCfg;
    type Requires = ();
    const NAME: &'static str = "remove-condbr-else";

    fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, ()>) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut reshape = cx.mutate();
        let from = reshape
            .function()
            .basic_blocks()
            .expect("coherent function body")
            .find(|bb| bb.name().as_deref() == Some(self.from_name))
            .expect("`from` block is present");
        reshape.edit_cond_br(from.id())?.remove_else()?;
        Ok(reshape.done())
    }
}

/// A `ReshapeCfg` pass that removes `from_name`'s `cond_br` then-edge via
/// `edit_cond_br(from.id())?.remove_then()`, collapsing the `cond_br` to a `br` to
/// the surviving else-arm.
struct RemoveCondBrThen {
    from_name: &'static str,
}

impl<B: ModuleBrand> FunctionPass<B> for RemoveCondBrThen {
    type Access = ReshapeCfg;
    type Requires = ();
    const NAME: &'static str = "remove-condbr-then";

    fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, ()>) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut reshape = cx.mutate();
        let from = reshape
            .function()
            .basic_blocks()
            .expect("coherent function body")
            .find(|bb| bb.name().as_deref() == Some(self.from_name))
            .expect("`from` block is present");
        reshape.edit_cond_br(from.id())?.remove_then()?;
        Ok(reshape.done())
    }
}

/// `redirect_then` retargets the then-arm of a `cond_br` onto `new` and
/// seeds `new`'s head-phi with the supplied value; the output re-verifies.
#[test]
fn redirect_edge_retargets_a_cond_br_arm() -> Result<(), IrError> {
    let mut module = module_new!("redirect-condbr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let old = m.resolve(f)?.append_basic_block(&mut key, "old")?;
    let other = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    // new(%np: i32): a head-phi block param seeded by the redirect.
    let (new, new_params) = IrBuilder::new_for::<Dyn>(&mut key).append_block_with_params(
        m.resolve(f)?,
        &[i32_ty.as_type()],
        "new",
    )?;
    let old_lbl = old.id();
    let other_lbl = other.id();
    let new_dyn = new.id();

    // entry: %ev = add %a, 3 ; cond_br (%a == 0) ? old : other
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let ev = b.int_add(a, 3_i32, "ev")?;
    let c = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "c")?;
    b.cond_br(c, old_lbl, other_lbl)?;

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(old)?;
    b.ret(i32_ty.const_int(0_u32))?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(other)?;
    b.ret(i32_ty.const_int(1_u32))?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(new)?;
    let np: IntValue<'_, i32, _> = new_params[0].try_into()?;
    b.ret(np)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RedirectCondBrThen {
        from_name: "entry",
        new_to: new_dyn,
        phi_values: vec![verified.resolve(ev)?.as_erased().id()],
    };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;
    let reverified = out.verify().expect("redirect_then output must re-verify");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("[ %ev, %entry ]"),
        "new's phi must gain the entry incoming, got:\n{printed}"
    );
    // Pin the WHOLE terminator: only the then-arm may be retargeted. An
    // impl that retargeted both arms would emit `label %new, label %new` and
    // still satisfy a bare `contains("label %new")` + `!contains("label
    // %old")`, so those two checks alone cannot catch it.
    assert!(
        printed.contains("br i1 %c, label %new, label %other"),
        "only the then-arm may be retargeted (else-arm must still be other), got:\n{printed}"
    );
    assert!(
        !printed.contains("label %old"),
        "no branch may still target old, got:\n{printed}"
    );
    Ok(())
}

/// `remove_else` on a `cond_br` collapses it to an unconditional
/// `br` to the surviving then-target, drops the removed successor's
/// `from`-incomings, and deregisters the now-dead condition operand.
///
/// ```text
/// entry(a): %ev = add %a, 3 ; %c = icmp eq %a, 0
///           br %c ? keep() : drop(%ev)
/// keep:     %kv = add %a, 7 ; br drop(%kv)
/// drop(%dp): ret %dp          ; preds {entry, keep}
/// ```
///
/// Removing the else-arm (`drop`) must leave `entry: br label %keep`, `drop`'s
/// phi holding only `[ %kv, %keep ]`, and `%c` with no uses. `drop` keeps a
/// second predecessor (`keep`) on purpose, so the phi genuinely *loses one
/// incoming* rather than being emptied.
#[test]
fn remove_edge_collapses_cond_br_to_br() -> Result<(), IrError> {
    let mut module = module_new!("remove-condbr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let keep = m.resolve(f)?.append_basic_block(&mut key, "keep")?;
    // drop(%dp: i32): reached from BOTH entry and keep.
    let (drop_bb, drop_params) = IrBuilder::new_for::<Dyn>(&mut key).append_block_with_params(
        m.resolve(f)?,
        &[i32_ty.as_type()],
        "drop",
    )?;
    let keep_lbl = keep.id();
    let drop_lbl = drop_bb.id();

    // entry: %ev = add %a, 3 ; br (%a == 0) ? keep() : drop(%ev)
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let ev = b.int_add(a, 3_i32, "ev")?;
    let c = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "c")?;
    b.cond_br_with_args(c, keep_lbl, &[], drop_lbl, &[m.resolve(ev)?.as_erased()])?;

    // keep: %kv = add %a, 7 ; br drop(%kv)
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(keep)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let kv = b.int_add(a, 7_i32, "kv")?;
    b.br_with_args(drop_lbl, &[m.resolve(kv)?.as_erased()])?;

    // drop: ret %dp
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(drop_bb)?;
    let dp: IntValue<'_, i32, _> = drop_params[0].try_into()?;
    b.ret(dp)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RemoveCondBrElse { from_name: "entry" };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;

    // The condition is no longer an operand of the (now unconditional)
    // branch — the collapse deregistered it. Nothing in `verify()` checks
    // use-list consistency, so assert it directly.
    assert!(
        !out.resolve(c)?.as_erased().has_uses()?,
        "the collapse must deregister the dead condition operand"
    );

    let reverified = out.verify().expect("collapsed output must re-verify");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("br label %keep"),
        "cond_br must collapse to `br label %keep`, got:\n{printed}"
    );
    assert!(
        !printed.contains("br i1"),
        "the conditional branch must be gone, got:\n{printed}"
    );
    assert!(
        !printed.contains("[ %ev, %entry ]"),
        "drop's phi must lose its entry incoming, got:\n{printed}"
    );
    assert!(
        printed.contains("[ %kv, %keep ]"),
        "drop's phi must keep its surviving (keep) incoming, got:\n{printed}"
    );
    Ok(())
}

/// `redirect` retargets an unconditional `br` and seeds the new target's
/// head-phi; the output re-verifies.
#[test]
fn redirect_edge_retargets_an_unconditional_br() -> Result<(), IrError> {
    let mut module = module_new!("redirect-br")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let old = m.resolve(f)?.append_basic_block(&mut key, "old")?;
    let (new, new_params) = IrBuilder::new_for::<Dyn>(&mut key).append_block_with_params(
        m.resolve(f)?,
        &[i32_ty.as_type()],
        "new",
    )?;
    let old_lbl = old.id();
    let new_dyn = new.id();

    // entry: %ev = add %a, 3 ; br old
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let ev = b.int_add(a, 3_i32, "ev")?;
    b.br(old_lbl)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(old)?;
    b.ret(i32_ty.const_int(0_u32))?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(new)?;
    let np: IntValue<'_, i32, _> = new_params[0].try_into()?;
    b.ret(np)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RedirectBr {
        from_name: "entry",
        new_to: new_dyn,
        phi_values: vec![verified.resolve(ev)?.as_erased().id()],
    };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;
    let reverified = out.verify().expect("redirect output must re-verify");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("br label %new"),
        "the br must now target new, got:\n{printed}"
    );
    assert!(
        printed.contains("[ %ev, %entry ]"),
        "new's phi must gain the entry incoming, got:\n{printed}"
    );
    Ok(())
}

// Removing the sole edge of an unconditional `br` is no longer a *runtime*
// rejection: `edit_br` yields a `BrEdit`, which carries only `redirect` — there
// is no `remove_*` method to call, so the edit is a *compile* error (`E0599 no
// method`) rather than an `IrError`. The old runtime-rejection test is therefore
// gone; the compile-time guarantee is covered by the typed-edit compile-fail
// fixtures.

/// The function id plus the `old`/`new` `Dyn` block ids returned by
/// [`build_cond_br_pair`].
type CondBrPairBuild<B> = IrResult<(
    llvmkit_ir::FunctionId<Dyn, B>,
    BlockId<Dyn, B>,
    BlockId<Dyn, B>,
)>;

/// Builds `entry: br %c ? t : e` with the two arms pointed at `t_name`/`e_name`,
/// plus a spare `new` block — the shared skeleton for the branch-edge rejection
/// guards below. Returns the function and the `Dyn` labels for `old`/`new`.
fn build_cond_br_pair<'ctx, B: UniqueBrand + 'ctx>(
    key: &mut LayoutToken<'ctx, B>,
    then_is_new: bool,
) -> CondBrPairBuild<B> {
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m
        .function_type(i32_ty, [i32_ty.as_type()])
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "entry")
        .expect("append block");
    let old = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "old")
        .expect("append block");
    let new = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(key, "new")
        .expect("append block");
    let old_lbl = old.id();
    let new_lbl = new.id();
    let old_dyn = old_lbl;
    let new_dyn = new_lbl;

    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(entry)
        .expect("open block");
    let a: IntValue<'_, i32, _> = m.resolve(f).expect("live ID").param(0)?.try_into()?;
    let c = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "c")?;
    if then_is_new {
        // entry: br %c ? old : new  — the else-arm ALREADY reaches `new`.
        b.cond_br(c, old_lbl, new_lbl)?;
    } else {
        // entry: br %c ? old : old  — BOTH arms reach `old`.
        b.cond_br(c, old_lbl, old_lbl)?;
    }
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(old)
        .expect("open block");
    b.ret(i32_ty.const_int(0_u32))?;
    let b = IrBuilder::new_for::<Dyn>(key)
        .position_at_end(new)
        .expect("open block");
    b.ret(i32_ty.const_int(1_u32))?;

    Ok((f, old_dyn, new_dyn))
}

/// SEMANTIC CHANGE (former error, now valid): removing the then-arm of a
/// `cond_br` whose BOTH arms target the same block collapses it to `br old`.
/// The old dynamic `remove_edge(from, to)` rejected this as ambiguous ("both
/// arms target `to`; removing it would leave no successor"), but the role-named
/// `remove_then` is unambiguous even when `then == else == old` — one arm is
/// named, the survivor (`else`, also `old`) remains — so there is nothing to
/// reject. This is a positive test of that now-valid collapse.
#[test]
fn remove_then_on_cond_br_with_both_arms_to_same_collapses() -> Result<(), IrError> {
    let mut module = module_new!("remove-condbr-both")?;
    let mut key = module.layout_token();
    let (f, _old_dyn, _new_dyn) = build_cond_br_pair(&mut key, false)?;
    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RemoveCondBrThen { from_name: "entry" };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;
    let reverified = out.verify().expect("collapse output must re-verify");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("br label %old"),
        "both-arms-to-old cond_br must collapse to `br label %old`, got:\n{printed}"
    );
    assert!(
        !printed.contains("br i1"),
        "the conditional branch must be gone after the collapse, got:\n{printed}"
    );
    Ok(())
}

/// SEMANTIC CHANGE (former error, now valid): redirecting the then-arm of a
/// `cond_br` whose BOTH arms target `old` retargets exactly that one edge,
/// leaving `br %c ? new : old`. The old dynamic `redirect_edge(from, old, new)`
/// rejected the two-edge `old` as ambiguous ("reaches `old_to` through multiple
/// edges"); the role-named `redirect_then` names the arm, so one edge is
/// retargeted unambiguously. This is a positive test of that now-valid redirect.
#[test]
fn redirect_then_on_cond_br_with_both_arms_to_same_retargets_one() -> Result<(), IrError> {
    let mut module = module_new!("redirect-condbr-multi")?;
    let mut key = module.layout_token();
    let (f, _old_dyn, new_dyn) = build_cond_br_pair(&mut key, false)?;
    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RedirectCondBrThen {
        from_name: "entry",
        new_to: new_dyn,
        phi_values: vec![],
    };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;
    let reverified = out.verify().expect("redirect_then output must re-verify");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("br i1 %c, label %new, label %old"),
        "only the then-arm may be retargeted (else-arm stays old), got:\n{printed}"
    );
    Ok(())
}

/// `redirect_then` rejects a `cond_br` whose OTHER (else) arm already targets
/// `new_to` — redirect mints a fresh edge, so the new target's phis would
/// otherwise gain a second incoming from the same predecessor.
#[test]
fn redirect_edge_rejects_cond_br_already_reaching_new() -> Result<(), IrError> {
    let mut module = module_new!("redirect-condbr-already")?;
    let mut key = module.layout_token();
    let (f, _old_dyn, new_dyn) = build_cond_br_pair(&mut key, true)?;
    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RedirectCondBrThen {
        from_name: "entry",
        new_to: new_dyn,
        phi_values: vec![],
    };
    let err = run_function_pass(pass, verified, f, &mut analyses)
        .expect_err("an already-reached new_to must be rejected");
    assert_eq!(err, IrError::from(llvmkit_ir::CfgEditError::AlreadyReaches));
    Ok(())
}

// ---------------------------------------------------------------------------
// Surviving-parallel-edge phi maintenance on `cond_br %c, X, X`.
//
// The role-named `remove_then`/`redirect_then` reach a case the old
// target-based `remove_edge`/`redirect_edge` rejected: editing ONE arm of a
// `cond_br` whose BOTH arms target the same block `X`. After the edit `from`
// STILL reaches `X` through the untouched parallel arm, so `X`'s phi must retain
// exactly one `from` incoming — dropping all of them (the correct behavior only
// when `from` fully stops reaching `X`) under-counts and makes `verify()` report
// `PhiPredecessorMismatch`. The `build_cond_br_pair`-based tests above pass only
// because their shared target has no phi; these give it one.
// ---------------------------------------------------------------------------

/// Build a `cond_br %c, shared, shared` (both arms → `shared`) whose target
/// carries a head phi, with a third predecessor `keep` so `shared` has three
/// predecessors: `src` (×2, via the parallel arms) and `keep` (×1). Editing one
/// arm of `src`'s branch must leave `shared` reachable from `src` through the
/// surviving arm, so `shared`'s phi must retain exactly one `src` incoming.
///
/// ```text
/// entry(a): %c0 = icmp eq %a, 0 ; cond_br %c0, src, keep
/// src(a):   %sv = add %a, 3 ; %c1 = icmp eq %a, 1
///           cond_br %c1, shared(%sv), shared(%sv)   ; BOTH arms → shared
/// keep(a):  %kv = add %a, 7 ; br shared(%kv)
/// shared(%sp): ret %sp                              ; preds {src, src, keep}
/// ```
///
/// Returns the function plus `new`'s `Dyn` label (a spare, phi-less block for the
/// redirect test — a redirect onto it seeds an empty `phi_values`).
fn build_cond_br_both_arms_phi<'ctx, B: UniqueBrand + 'ctx>(
    key: &mut LayoutToken<'ctx, B>,
) -> IrResult<(llvmkit_ir::FunctionId<Dyn, B>, BlockId<Dyn, B>)> {
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(key, "entry")?;
    let src = m.resolve(f)?.append_basic_block(key, "src")?;
    let keep = m.resolve(f)?.append_basic_block(key, "keep")?;
    let new = m.resolve(f)?.append_basic_block(key, "new")?;
    // shared(%sp: i32): reached from `src` via BOTH cond_br arms and from `keep`.
    let (shared, shared_params) = IrBuilder::new_for::<Dyn>(key).append_block_with_params(
        m.resolve(f)?,
        &[i32_ty.as_type()],
        "shared",
    )?;
    let src_lbl = src.id();
    let keep_lbl = keep.id();
    let shared_lbl = shared.id();
    let new_dyn = new.id();

    // entry: cond_br (%a == 0) ? src : keep
    let b = IrBuilder::new_for::<Dyn>(key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let c0 = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "c0")?;
    b.cond_br(c0, src_lbl, keep_lbl)?;

    // src: %sv = add %a, 3 ; cond_br (%a == 1) ? shared(%sv) : shared(%sv)
    let b = IrBuilder::new_for::<Dyn>(key).position_at_end(src)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let sv = b.int_add(a, 3_i32, "sv")?;
    let c1 = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 1_i32, "c1")?;
    b.cond_br_with_args(
        c1,
        shared_lbl,
        &[m.resolve(sv)?.as_erased()],
        shared_lbl,
        &[m.resolve(sv)?.as_erased()],
    )?;

    // keep: %kv = add %a, 7 ; br shared(%kv)
    let b = IrBuilder::new_for::<Dyn>(key).position_at_end(keep)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let kv = b.int_add(a, 7_i32, "kv")?;
    b.br_with_args(shared_lbl, &[m.resolve(kv)?.as_erased()])?;

    // shared: ret %sp
    let b = IrBuilder::new_for::<Dyn>(key).position_at_end(shared)?;
    let sp: IntValue<'_, i32, _> = shared_params[0].try_into()?;
    b.ret(sp)?;

    // new: ret 1  (no phi — a redirect onto it seeds an empty phi_values)
    let b = IrBuilder::new_for::<Dyn>(key).position_at_end(new)?;
    b.ret(i32_ty.const_int(1_u32))?;

    Ok((f, new_dyn))
}

/// SURVIVING-PARALLEL-EDGE (remove): `remove_then` on a `cond_br %c, shared,
/// shared` collapses it to `br shared`, so `src` STILL reaches `shared` through
/// the surviving (else) arm. `shared`'s phi must therefore KEEP one `src`
/// incoming (alongside its `keep` incoming), not drop both.
///
/// Before the fix, `remove_slot` dropped every `src` incoming unconditionally,
/// leaving `shared`'s phi with only `[ %kv, %keep ]` (1 entry) against 2
/// predecessors — `verify()` fails with `PhiPredecessorMismatch` ("phi has 1
/// incoming entries but block has 2 predecessors").
#[test]
fn remove_then_keeps_surviving_parallel_edge_phi_incoming() -> Result<(), IrError> {
    let mut module = module_new!("remove-parallel-phi")?;
    let mut key = module.layout_token();
    let (f, _new_dyn) = build_cond_br_both_arms_phi(&mut key)?;
    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RemoveCondBrThen { from_name: "src" };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;

    let reverified = out
        .verify()
        .expect("collapse must re-verify: shared keeps one src incoming for the surviving arm");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("br label %shared"),
        "both-arms cond_br must collapse to `br label %shared`, got:\n{printed}"
    );
    // shared retains exactly one `src` incoming (surviving arm) plus its
    // `keep` incoming: two entries for two predecessors.
    assert!(
        printed.contains("[ %sv, %src ]"),
        "shared's phi must keep one src incoming for the surviving arm, got:\n{printed}"
    );
    assert!(
        printed.contains("[ %kv, %keep ]"),
        "shared's phi must keep its keep incoming, got:\n{printed}"
    );
    Ok(())
}

/// SURVIVING-PARALLEL-EDGE (redirect): `redirect_then` on a `cond_br %c, shared,
/// shared` retargets only the then-arm onto `new`, leaving the else-arm at
/// `shared`. `src` STILL reaches `shared` through the surviving else-arm, so
/// `shared`'s phi must KEEP one `src` incoming.
///
/// Before the fix, the redirect dropped every `src` incoming from `shared`,
/// leaving `[ %kv, %keep ]` (1 entry) against 2 predecessors — `verify()` fails
/// with `PhiPredecessorMismatch`.
#[test]
fn redirect_then_keeps_surviving_parallel_edge_phi_incoming() -> Result<(), IrError> {
    let mut module = module_new!("redirect-parallel-phi")?;
    let mut key = module.layout_token();
    let (f, new_dyn) = build_cond_br_both_arms_phi(&mut key)?;
    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RedirectCondBrThen {
        from_name: "src",
        new_to: new_dyn,
        phi_values: vec![],
    };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;

    let reverified = out
        .verify()
        .expect("redirect must re-verify: shared keeps one src incoming for the surviving arm");
    let printed = format!("{reverified}");
    assert!(
        printed.contains("br i1 %c1, label %new, label %shared"),
        "only the then-arm may be retargeted (else-arm stays shared), got:\n{printed}"
    );
    assert!(
        printed.contains("[ %sv, %src ]"),
        "shared's phi must keep one src incoming for the surviving arm, got:\n{printed}"
    );
    assert!(
        printed.contains("[ %kv, %keep ]"),
        "shared's phi must keep its keep incoming, got:\n{printed}"
    );
    Ok(())
}

/// llvmkit-specific repair boundary for llvm/lib/IR/Verifier.cpp,
/// Verifier::verifyDominatesUse. The return still uses the bypassed definition.
fn repair_fixture() -> IrResult<llvmkit_ir::Module<llvmkit_ir::DynBrand, llvmkit_ir::Verified>> {
    let mut module = llvmkit_ir::Module::dynamic("verify-before-repair")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let signature = ir.function_type(ty, [ty.as_type()])?;
    let f = layout
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let function = ir.resolve(f)?;
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let def = function.append_basic_block(&mut layout, "def")?;
    let out = function.append_basic_block(&mut layout, "out")?;
    let input: IntValue<'_, i32, _> = function.param(0)?.try_into()?;
    IrBuilder::new_for::<Dyn>(&mut layout)
        .try_position_at_end(entry)?
        .br(def.id())?;
    let builder = IrBuilder::new_for::<Dyn>(&mut layout).try_position_at_end(def)?;
    let value = builder.int_add(input, 1i32, "value")?;
    builder.br(out.id())?;
    IrBuilder::new_for::<Dyn>(&mut layout)
        .try_position_at_end(out)?
        .ret(value)?;
    module.verify()
}

/// llvmkit-specific repair boundary for llvm/lib/IR/Verifier.cpp,
/// Verifier::verifyDominatesUse. A hand-written pass can restore the path
/// after a refused read, then obtain a repaired analysis.
#[test]
fn mid_reshape_verifies_dominance_before_invoking_repair() -> IrResult<()> {
    use llvmkit_ir::{
        CfgIncremental, CfgUpdate, DynBrand, FunctionAnalysis, FunctionAnalysisQueries,
        FunctionAnalysisResult, FunctionView, PrefetchableAnalysis, RepairOutcome,
    };
    use std::{cell::Cell, rc::Rc};

    #[derive(Clone)]
    struct Probe(Rc<Cell<usize>>);

    impl<'ctx> FunctionAnalysisResult<'ctx, DynBrand> for Probe {}
    impl<'ctx> PrefetchableAnalysis<'ctx, DynBrand> for Probe {}

    impl<'ctx> FunctionAnalysis<'ctx, DynBrand> for Probe {
        type Result = Self;

        fn run<'v>(
            &self,
            _: FunctionView<'v, DynBrand>,
            _: FunctionAnalysisQueries<'_, 'ctx, DynBrand>,
        ) -> IrResult<Self>
        where
            'ctx: 'v,
        {
            Ok(self.clone())
        }
    }

    impl<'ctx> CfgIncremental<'ctx, DynBrand> for Probe {
        fn apply_updates<'v>(
            &mut self,
            _: &[CfgUpdate<DynBrand>],
            _: FunctionView<'v, DynBrand>,
        ) -> RepairOutcome
        where
            'ctx: 'v,
        {
            self.0.set(self.0.get() + 1);
            RepairOutcome::Repaired
        }

        fn recompute<'v>(_: FunctionView<'v, DynBrand>) -> IrResult<Self>
        where
            'ctx: 'v,
        {
            unreachable!("the hook always accepts")
        }
    }

    struct BypassDefinition;

    impl FunctionPass<DynBrand> for BypassDefinition {
        type Access = ReshapeCfg;
        type Requires = (Probe,);
        const NAME: &'static str = "bypass-definition";

        fn run<'m, 'ctx>(
            &mut self,
            cx: FnCx<'m, '_, 'ctx, DynBrand, ReshapeCfg, Self::Requires>,
        ) -> IrResult<FnReport<DynBrand>>
        where
            'ctx: 'm,
            Self: 'ctx,
        {
            let calls = Rc::clone(&cx.analysis::<Probe, _>().0);
            let mut editor = cx.mutate();
            let mut blocks = editor
                .function()
                .basic_blocks()
                .expect("coherent function body");
            let entry = blocks.next().unwrap().id();
            let def = blocks.next().unwrap().id();
            let out = blocks.next().unwrap().id();

            editor.edit_br(entry)?.redirect(out, &[])?;
            let invalid = editor.analysis_repaired::<Probe, _>();
            assert_eq!(calls.get(), 0, "the repair hook saw invalid IR");
            assert!(matches!(invalid, Err(IrError::VerifierFailure { .. })));

            editor.edit_br(entry)?.redirect(def, &[])?;
            editor.analysis_repaired::<Probe, _>()?;
            assert_eq!(calls.get(), 1);
            Ok(editor.done())
        }
    }

    let module = repair_fixture()?;
    let f = module.as_view().functions()?.next().unwrap().id();
    let mut analyses = Analyses::new();
    analyses.register_cfg_analysis(Probe(Rc::new(Cell::new(0))));
    run_function_pass(BypassDefinition, module, f, &mut analyses)?.verify()?;
    Ok(())
}

/// llvmkit-specific cache parity for llvm/include/llvm/IR/PassManagerImpl.h,
/// PassManager::run and llvm/lib/IR/Verifier.cpp, Verifier::verifyDominatesUse.
/// A nonempty CFG log must hit the same verifier boundary with or without a tree.
#[test]
fn cfg_verification_is_independent_of_cached_analyses() -> IrResult<()> {
    use llvmkit_ir::{
        Dominators, DynBrand, FunctionPhases, iterative_function, require_dominator_tree,
    };

    for warm in [false, true] {
        let module = repair_fixture()?;
        let function = module.as_view().functions()?.next().unwrap();
        let f = function.id();
        let (entry, def, out) = {
            let mut blocks = function.basic_blocks().expect("coherent function body");
            (
                blocks.next().unwrap().id(),
                blocks.next().unwrap().id(),
                blocks.next().unwrap().id(),
            )
        };
        let mut analyses = Analyses::new();
        let pass = iterative_function(move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
            if warm {
                phases.read(|_: Dominators<'_, DynBrand>| ())?;
            }
            let changed = phases.edit(|editor| editor.edit_br(entry)?.redirect(out, &[]));
            assert!(matches!(changed, Err(IrError::VerifierFailure { .. })));
            // A verifier refusal preserves the completed redirect. A subsequent
            // editor can repair it before requesting any analysis.
            phases.edit(|editor| editor.edit_br(entry)?.redirect(def, &[]))
        });
        let mut module = run_function_pass(pass, module, f, &mut analyses)?.verify()?;
        if warm {
            module = run_function_pass(require_dominator_tree(), module, f, &mut analyses)?;
        }
        let pass = RedirectBr {
            from_name: "entry",
            new_to: out,
            phi_values: vec![],
        };
        assert!(matches!(
            run_function_pass(pass, module, f, &mut analyses),
            Err(IrError::VerifierFailure { .. })
        ));
    }
    Ok(())
}
