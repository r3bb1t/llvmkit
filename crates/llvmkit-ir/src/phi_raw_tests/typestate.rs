//! Relocated raw-phi construction mechanics: the builder-id → typed-handle
//! round-trip for every phi family, `PhiKind` rediscovery, phi-head placement,
//! and a deliberately self-referential phi-iteration shape. These cases drive
//! the raw `build_*_phi`/`add_incoming` surface that block-argument authoring
//! cannot express. Ported from `tests/builder_typestate_phi.rs` and the phi
//! test extracted from `tests/builder_typestate_termination.rs`.
//!
//! The `Open -> Closed -> finish` finalisation typestate these cases were
//! written against was retired in cycle B (slice B1g): the phi builders now
//! hand back a `Copy` [`crate::PhiInstId`]-family id, and a re-mintable view
//! cannot carry a linear "only one open capability" guarantee — so the marker
//! would have gated nothing. What the guarantee actually rests on is
//! visibility: `build_*_phi` and `add_incoming` are crate-internal, so no
//! external caller can observe or extend a phi mid-construction. The
//! assertions below are otherwise unchanged.

use crate::{
    Dyn, FloatDyn, FloatValue, InstructionKind, IntValue, IrBuilder, IrError, Linkage, PhiKind,
};

/// The builder-id → typed-handle round-trip applies to every phi family, not
/// just the integer one: viewing the `fp` and `pointer` ids yields the
/// family-typed handles, which read back their (zero) incoming count. Covers
/// `FpPhiInstId`/`PointerPhiInstId` (the int case is
/// `phi_reads_back_all_incomings`).
#[test]
fn fp_and_pointer_phi_ids_view_back_to_typed_handles() -> Result<(), IrError> {
    let mut module = crate::module_new!("phi_view_fp_ptr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f64_ty = m.f64_type();
    let fn_ty = m.function_type_no_parameters(f64_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let bb = m.resolve(f)?.append_basic_block(&mut key, "bb")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;

    // The ids resolve to the fp and pointer handles exactly as the int id
    // resolves to `PhiInst`. No incomings are added, so both read back a
    // count of zero.
    let fp_phi = b.resolve(b.fp_phi::<f64, _>("fp")?)?;
    let ptr_phi = b.resolve(b.pointer_phi("pp")?)?;
    assert_eq!(fp_phi.incoming_count(), 0);
    assert_eq!(ptr_phi.incoming_count(), 0);
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest,
/// CreateCondBr)` constructive shape, extended to read the phi back after
/// every incoming is in place. The structural assertions
/// (`incoming_count`, two distinct incoming blocks) mirror upstream's
/// `EXPECT_EQ(P->getNumIncomingValues(), 2)` style.
#[test]
fn phi_reads_back_all_incomings() -> Result<(), IrError> {
    let mut module = crate::module_new!("phi_finish")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let other = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    let join = m.resolve(f)?.append_basic_block(&mut key, "join")?;
    let entry_label = entry.id();
    let other_label = other.id();

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.br(&join)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(other)?;
    b.br(&join)?;

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(join)?;
    let phi = b
        .resolve(b.int_phi::<i32, _>("p")?)?
        .add_incoming(1_i32, entry_label)?
        .add_incoming(2_i32, other_label)?;

    // Read accessors. Mirrors upstream `P->getNumIncomingValues()`.
    assert_eq!(phi.incoming_count(), 2);
    let (_, incoming0) = phi.incoming(0)?;
    let (_, incoming1) = phi.incoming(1)?;
    assert_ne!(incoming0, incoming1);

    // The phi result is usable as an operand.
    b.ret(phi.as_int_value())?;
    let text = format!("{m}");
    assert!(
        text.contains("%p = phi i32 [ 1, %entry ], [ 2, %other ]"),
        "got:\n{text}"
    );
    Ok(())
}

/// Rediscovering a phi through `InstructionKind::Phi` narrows to a variant
/// chosen from the phi's *result type* — an `f64` phi is `PhiKind::Fp` (with
/// `as_float_value`), not the old integer-flavored handle whose
/// `as_int_value()` lied. Guards the core of the `PhiKind` split.
#[test]
fn rediscovered_phi_narrows_to_result_type() -> Result<(), IrError> {
    let mut module = crate::module_new!("phi_kind_rediscovery")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let bb = m.resolve(f)?.append_basic_block(&mut key, "bb")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;

    let int_phi = b.resolve(b.int_phi::<i32, _>("ip")?)?;
    let fp_phi = b.resolve(b.fp_phi::<f64, _>("fp")?)?;
    let ptr_phi = b.resolve(b.pointer_phi("pp")?)?;

    assert!(matches!(
        int_phi.as_view().kind(),
        Some(InstructionKind::Phi(PhiKind::Int(_)))
    ));

    // The f64 phi comes back as `Fp`, never a lying `Int`.
    let Some(InstructionKind::Phi(PhiKind::Fp(fp))) = fp_phi.as_view().kind() else {
        panic!("expected float phi to rediscover as PhiKind::Fp");
    };
    let _fp_result: FloatValue<'_, FloatDyn, _> = fp.as_float_value();

    assert!(matches!(
        ptr_phi.as_view().kind(),
        Some(InstructionKind::Phi(PhiKind::Ptr(_)))
    ));
    Ok(())
}

/// Phis are placed at the block's phi head no matter where the cursor is.
/// Before this change the phi landed after the add (cursor position) and
/// only `Module::verify()` caught the misplacement (`PhiNotAtTop`). The
/// builder now inserts at the phi head, so the placement is correct by
/// construction. Exercises `int_phi_dyn` (the runtime-width path).
#[test]
fn build_phi_inserts_at_phi_head_not_cursor() -> Result<(), IrError> {
    let mut module = crate::module_new!("phi_head")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let other = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    let join = m.resolve(f)?.append_basic_block(&mut key, "join")?;
    let entry_label = entry.id();
    let other_label = other.id();
    let join_label = join.id();

    // Two predecessors so the join phi has a full incoming set.
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.br(join_label)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(other)?;
    b.br(join_label)?;

    // In `join`, emit a NON-phi first (`%x = add`), THEN build the phi
    // while the cursor sits at the end of the block. The phi must still
    // land at the block's phi head, ahead of the add.
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(join)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let _x = b.int_add(a, 1_i32, "x")?;
    let i32_dyn = m.custom_width_int_type(32)?;
    let _phi = b
        .resolve(b.int_phi_dyn(i32_dyn, "p")?)?
        .add_incoming(a.as_dyn(), entry_label)?
        .add_incoming(a.as_dyn(), other_label)?;
    b.ret(a)?;

    let text = format!("{m}");
    let phi_pos = text
        .find("%p = phi")
        .unwrap_or_else(|| panic!("expected `%p = phi` in output; got:\n{text}"));
    let add_pos = text
        .find("%x = add")
        .unwrap_or_else(|| panic!("expected `%x = add` in output; got:\n{text}"));
    // (a) the phi prints BEFORE the add — it was moved to the phi head.
    assert!(
        phi_pos < add_pos,
        "phi must print before the add at the block's phi head; got:\n{text}"
    );
    // (b) the module verifies (no PhiNotAtTop).
    module.verify()?;
    Ok(())
}

/// Two phis built AFTER a non-phi both land at the block's phi head and keep
/// their RELATIVE order: `p1` (built first) prints before `p2` (built
/// second), and both print before the non-phi `%x = add`.
#[test]
fn two_phis_built_after_nonphi_keep_relative_order() -> Result<(), IrError> {
    let mut module = crate::module_new!("phi_head_order")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let other = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    let join = m.resolve(f)?.append_basic_block(&mut key, "join")?;
    let entry_label = entry.id();
    let other_label = other.id();
    let join_label = join.id();

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.br(join_label)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(other)?;
    b.br(join_label)?;

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(join)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let _x = b.int_add(a, 1_i32, "x")?;
    // p1 then p2, both after the add. Head placement must not reverse
    // them: p1 stays ahead of p2.
    let _p1 = b
        .resolve(b.int_phi::<i32, _>("p1")?)?
        .add_incoming(1_i32, entry_label)?
        .add_incoming(2_i32, other_label)?;
    let _p2 = b
        .resolve(b.int_phi::<i32, _>("p2")?)?
        .add_incoming(3_i32, entry_label)?
        .add_incoming(4_i32, other_label)?;
    b.ret(a)?;

    let text = format!("{m}");
    let p1_pos = text
        .find("%p1 = phi")
        .unwrap_or_else(|| panic!("expected `%p1 = phi` in output; got:\n{text}"));
    let p2_pos = text
        .find("%p2 = phi")
        .unwrap_or_else(|| panic!("expected `%p2 = phi` in output; got:\n{text}"));
    let add_pos = text
        .find("%x = add")
        .unwrap_or_else(|| panic!("expected `%x = add` in output; got:\n{text}"));
    assert!(
        p1_pos < p2_pos,
        "p1 (built first) must print before p2 at the phi head; got:\n{text}"
    );
    assert!(
        p2_pos < add_pos,
        "both phis must print before the non-phi add; got:\n{text}"
    );
    module.verify()?;
    Ok(())
}

/// Port of `unittests/IR/BasicBlockTest.cpp::TEST(BasicBlockTest, PhiRange)`
/// (the phi-iteration assertion `EXPECT_EQ(std::distance(Phis.begin(),
/// Phis.end()), 3)`). Upstream's filter-iterator over `BB`'s
/// instructions is mirrored here by collecting and counting the
/// phi-handle subset.
#[test]
fn phi_range_iterates_three_phis() -> Result<(), IrError> {
    let mut module = crate::module_new!("p")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, Vec::<crate::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("p", fn_ty, Linkage::External)?;
    let bb = m.resolve(f)?.append_basic_block(&mut key, "bb")?;
    let bb_label = bb.id();

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;
    let p1 = b.resolve(b.int_phi::<i32, _>("phi.1")?)?;
    let p2 = b.resolve(b.int_phi::<i32, _>("phi.2")?)?;
    let p3 = b.resolve(b.int_phi::<i32, _>("phi.3")?)?;
    // Upstream wires `P1->addIncoming(P2, BB)` etc. via the same `BB`
    // (cycle). We add poisons referencing self -- the structural shape
    // matches the upstream phi count assertion regardless of operand
    // identities.
    let p1_value = p1.as_int_value();
    let p2_value = p2.as_int_value();
    let p3_value = p3.as_int_value();
    p1.add_incoming(0_i32, bb_label)?;
    p2.add_incoming(0_i32, bb_label)?;
    p3.add_incoming(0_i32, bb_label)?;
    let _sum = b.int_add(p1_value, p2_value, "sum")?;
    let (terminated_bb, _) = b.ret(p3_value)?;

    // Upstream `EXPECT_EQ(std::distance(Phis.begin(), Phis.end()), 3)`.
    let phi_count = terminated_bb
        .instructions()?
        .filter(|inst| matches!(inst.kind(), Some(crate::InstructionKind::Phi(_))))
        .count();
    assert_eq!(phi_count, 3);
    Ok(())
}

/// `incomings()` yields exactly the pairs the indexed `incoming(i)` accessor
/// yields, in the same order — on both the typed handle and the
/// variant-independent [`PhiKind`] rediscovery surface. Locks the snapshot
/// mirror of `SwitchInst::cases` added for idiomatic iteration; the indexed
/// accessor stays beside it.
#[test]
fn phi_incomings_match_indexed_access() -> Result<(), IrError> {
    let mut module = crate::module_new!("phi_incomings")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let other = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    let join = m.resolve(f)?.append_basic_block(&mut key, "join")?;
    let entry_label = entry.id();
    let other_label = other.id();

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.br(&join)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(other)?;
    b.br(&join)?;

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(join)?;
    let phi = b
        .resolve(b.int_phi::<i32, _>("p")?)?
        .add_incoming(1_i32, entry_label)?
        .add_incoming(2_i32, other_label)?;
    b.ret(phi.as_int_value())?;

    // Typed handle: `incomings()` mirrors `incoming(i)` pair-for-pair.
    assert_eq!(phi.incomings().len(), 2);
    for (index, (value, block)) in phi.incomings().enumerate() {
        let (indexed_value, indexed_block) = phi.incoming(index)?;
        assert_eq!(value, indexed_value);
        assert_eq!(block, indexed_block);
    }

    // Variant-independent `PhiKind` rediscovery mirrors the same pairs.
    let Some(InstructionKind::Phi(kind)) = phi.as_view().kind() else {
        panic!("expected the phi to rediscover as InstructionKind::Phi");
    };
    assert_eq!(kind.incomings().len(), 2);
    for (index, (value, block)) in kind.incomings().enumerate() {
        let (indexed_value, indexed_block) = kind.incoming(index)?;
        assert_eq!(value, indexed_value);
        assert_eq!(block, indexed_block);
    }
    Ok(())
}

/// User::setNumHungOffUseOperands checks Value::NumUserOperandsBits.
/// llvmkit-specific preflight at the real limit, without allocating giant
/// lists. SwitchInst::addCase grows the count by one in LLVM 22.
#[test]
fn hung_off_operand_limits_include_the_fixed_operands() {
    use crate::{
        IrError,
        instr_types::{HungOffOperands, Opcode},
    };
    const MAX: usize = (1 << 27) - 1;
    for (family, opcode, fixed) in [
        (HungOffOperands::Phi, Opcode::Phi, 0),
        (HungOffOperands::LandingPad, Opcode::LandingPad, 0),
        (HungOffOperands::Switch, Opcode::Switch, 2),
        (HungOffOperands::IndirectBr, Opcode::IndirectBr, 1),
        (
            HungOffOperands::CatchSwitch { unwind: false },
            Opcode::CatchSwitch,
            1,
        ),
        (
            HungOffOperands::CatchSwitch { unwind: true },
            Opcode::CatchSwitch,
            2,
        ),
    ] {
        let last = MAX - fixed;
        assert_eq!(family.require_room(last - 1, 1), Ok(()));
        assert_eq!(family.require_room(0, last), Ok(()));
        for (used, additional) in [(0, last + 1), (last, 1), (1, usize::MAX), (usize::MAX, 1)] {
            assert_eq!(
                family.require_room(used, additional),
                Err(IrError::TooManyInstructionOperands { opcode })
            );
        }
    }
}
