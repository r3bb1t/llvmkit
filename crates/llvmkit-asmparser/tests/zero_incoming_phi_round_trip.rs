//! Round-trip regression for the zero-incoming-phi hole in the typed edge-edit
//! surface (`edit_cond_br(..).remove_then`).
//!
//! Removing a block's only incoming edge empties its head phi. Before the fix,
//! the op left that phi in place with zero incomings and its users still
//! reading it. The fix mirrors LLVM `BasicBlock::removePredecessor`, which
//! removes each incoming through `PHINode::removeIncomingValue` with
//! `DeletePHIIfEmpty` set: "If the PHI node is dead, because it has zero
//! entries, nuke it now" — `replaceAllUsesWith(PoisonValue::get(getType()))`
//! then `eraseFromParent()`.
//!
//! No verifier rule stands behind this, and none should: the emptied block
//! here loses its only predecessor, so a leftover zero-entry phi would pass
//! `visitBasicBlock`'s `numIncoming == numPreds` on `0 == 0`, and a
//! bracket-less `%p = phi i32` is legal text besides —
//! `test/Assembler/zero-input-phi.ll` round-trips one through
//! `llvm-as | llvm-dis`. The assertions below are the guard.
//!
//! The IR is built through the public block-argument surface (a block parameter
//! *is* a head phi) and the reshape pass machinery — no crate-internal phi
//! builder — then reparsed with this crate's parser.

use llvmkit_asmparser::ll_parser::Parser;
use llvmkit_ir::{
    Analyses, Dyn, FnCx, FnReport, FunctionPass, IntValue, IrBuilder, IrError, IrResult, Linkage,
    Module, ModuleBrand, ReshapeCfg, module_new, run_function_pass,
};

/// A `ReshapeCfg` pass that removes the `from_name` block's `cond_br` then-edge
/// (its target is `to` by construction), collapsing the `cond_br` to a `br` to
/// the surviving else-arm.
struct RemoveEdge {
    from_name: &'static str,
}

impl<B: ModuleBrand> FunctionPass<B> for RemoveEdge {
    type Access = ReshapeCfg;
    type Requires = ();
    const NAME: &'static str = "remove-edge-empty-phi-rt";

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

/// Build IR whose `to` block has `entry` as its ONLY predecessor, remove the
/// `entry → to` edge (emptying `to`'s block-parameter phi), and return the
/// printed output.
///
/// ```text
/// entry(a): %c = icmp eq %a, 0
///           br %c ? to(%a) : other()
/// to(%p):   ret %p            ; preds { entry }  -- the sole edge
/// other:    ret 0
/// ```
fn build_and_empty_phi() -> IrResult<String> {
    // A helper, not a test body: `DynBrand` is registry-exempt, so
    // repeated or concurrent calls cannot collide on one brand.
    let mut module = Module::dynamic("empty-phi-build")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let other = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    // to(%p: i32): reached ONLY from entry.
    let (to_bb, to_params) = IrBuilder::new_for::<Dyn>(&mut key).append_block_with_params(
        m.resolve(f)?,
        &[i32_ty.as_type()],
        "to",
    )?;
    let to_lbl = to_bb.id();
    let other_lbl = other.id();

    // entry: %c = icmp eq %a, 0 ; br %c ? to(%a) : other()
    let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let c = b.icmp_eq(a, 0_i32, "c")?;
    b.cond_br_with_args(c, to_lbl, &[a.as_erased()], other_lbl, &[])?;

    // to: ret %p
    let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(to_bb)?;
    let p: IntValue<'_, i32, _> = to_params[0].try_into()?;
    b.ret(p)?;

    // other: ret 0
    let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(other)?;
    b.ret(i32_ty.const_int(0_u32))?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let pass = RemoveEdge { from_name: "entry" };
    let out = run_function_pass(pass, verified, f, &mut analyses)?;
    let reverified = out.verify().expect("remove_then output must re-verify");
    Ok(format!("{reverified}"))
}

/// The printed output of an edge removal that empties a phi must reparse and
/// re-verify. (A bracket-less `%p = phi i32` parses on both sides — see
/// `phi_real_incomings::zero_input_phi_still_parses` — so the reparse alone
/// would accept the buggy output too; the precise guard is that the emptied phi
/// is gone entirely, which the `= phi` assertion enforces.)
#[test]
fn emptied_phi_output_round_trips() -> Result<(), IrError> {
    let printed = build_and_empty_phi()?;

    // The emptied phi was erased (RAUW'd onto poison), not left bracket-less.
    assert!(
        !printed.contains("= phi"),
        "the emptied phi must be erased, not left bracket-less, got:\n{printed}"
    );
    assert!(
        printed.contains("ret i32 poison"),
        "the phi's user must have been RAUW'd onto poison, got:\n{printed}"
    );

    // The printed IR reparses and re-verifies through this crate's parser.
    {
        let mut m2 = module_new!("empty-phi-reparse")?;
        Parser::new(printed.as_bytes(), m2.layout_token())
            .expect("lexer primes")
            .parse_module()
            .expect("emptied-phi output must reparse");
        let reparsed = m2.verify().expect("reparsed IR must verify");
        let reprinted = format!("{reparsed}");
        assert!(
            !reprinted.contains("= phi"),
            "reparsed IR must still be phi-free, got:\n{reprinted}"
        );
    }
    Ok(())
}
