//! Construction-lifecycle typestate coverage (session T2). The
//! compile-time guarantees themselves are exercised by the trybuild
//! fixtures in `tests/compile_fail/`; this file ports the runtime-shape
//! upstream tests and confirms the typestate-aware API still produces
//! the same IR text.

use llvmkit_ir::{Dyn, IntValue, IrBuilder, IrError, Linkage, module_new};

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, CreateCondBr)`
/// (the cond-br arm: `Builder.CreateCondBr(cond, TBB, FBB)` produces a
/// terminator with two successors, then iterates both successor blocks
/// from the resulting `Instruction`). Upstream uses
/// `TI->getNumSuccessors()` / `TI->getSuccessor(i)`; we do not yet ship
/// a `Successors` API, so the structural assertion translates to
/// inspecting the AsmWriter output.
#[test]
fn cond_br_terminator_terminates_block() -> Result<(), IrError> {
    let mut module = module_new!("cb")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(void_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("cb", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let then_bb = m.resolve(f)?.append_basic_block(&mut key, "then")?;
    let else_bb = m.resolve(f)?.append_basic_block(&mut key, "else")?;

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let cond: llvmkit_ir::IntValueId<bool, _> =
        b.int_cmp(llvmkit_ir::IntPredicate::Eq, lhs, 0_i32, "cond")?;
    let (terminated_entry, term) = b.cond_br(cond, &then_bb, &else_bb)?;

    // Mirrors `EXPECT_EQ(BI, TI)` -- the returned terminator handle
    // matches the block's terminator.
    let term_in_block = terminated_entry
        .terminator()?
        .expect("terminated block has a terminator");
    assert_eq!(term.to_erased(), term_in_block.to_erased());

    // `br i1 ..., label %then, label %else` is the canonical form
    // (matches upstream `EXPECT_EQ(TBB, TI->getSuccessor(0))` /
    // `EXPECT_EQ(FBB, TI->getSuccessor(1))`).
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(then_bb)?;
    b.ret_void()?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(else_bb)?;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("br i1 %cond, label %then, label %else"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific (Doctrine D11): the termination-state typestate carries
/// no runtime data; verifying the cosmetic IR text still matches the
/// pre-T2 baseline guards against accidental AsmWriter regressions
/// when `BasicBlock<'ctx, R, Term>` gained its phantom parameter.
/// Closest upstream coverage:
/// `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, CreateCondBr)`.
#[test]
fn termination_typestate_does_not_change_asm_output() -> Result<(), IrError> {
    let mut module = module_new!("termination_asm")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let exit = m.resolve(f)?.append_basic_block(&mut key, "exit")?;

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.br(&exit)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(exit)?;
    b.ret_void()?;

    let expected = "; ModuleID = 'termination_asm'\n\
                    \n\
                    define void @g() {\n\
                    entry:\n  br label %exit\n\n\
                    exit:                                             ; preds = %entry\n  ret void\n}\n";
    assert_eq!(format!("{m}"), expected);
    Ok(())
}
