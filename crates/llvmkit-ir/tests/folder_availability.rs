use llvmkit_ir::{
    AddFlags, BinaryOpcode, BuilderError, DynBrand, InlineAsmOptions, IntValue, IrBuilder,
    IrBuilderFolder, IrError, IrResult, Linkage, Module, NoFolder, OverflowFlags, Value,
};

struct Reuse<'context>(Value<'context, DynBrand>);

impl<'context> IrBuilderFolder<'context, DynBrand> for Reuse<'context> {
    fn fold_no_wrap_bin_op_dyn(
        &self,
        _: llvmkit_ir::FoldWriter<'_, DynBrand>,
        _: BinaryOpcode,
        _: Value<'context, DynBrand>,
        _: Value<'context, DynBrand>,
        _: OverflowFlags,
    ) -> IrResult<Option<Value<'context, DynBrand>>> {
        Ok(Some(self.0))
    }
}

enum Cfg {
    Dominates,
    Bypasses,
    Open,
}

fn check_substitute(cfg: Cfg) -> IrResult<()> {
    let mut module = Module::dynamic("custom-fold")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.resolve(
        layout
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?,
    )?;
    let (argument,) = function.params();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let definition = function.append_basic_block(&mut layout, "definition")?;
    let merge = function.append_basic_block(&mut layout, "merge")?;

    let entry_builder = IrBuilder::with_folder(&mut layout, NoFolder).try_position_at_end(entry)?;
    if matches!(cfg, Cfg::Bypasses) {
        entry_builder.cond_br(true, definition.id(), merge.id())?;
    } else {
        entry_builder.br(definition.id())?;
    }
    let definition_builder =
        IrBuilder::with_folder(&mut layout, NoFolder).try_position_at_end(definition)?;
    let prior = definition_builder.int_add(argument, 0i32, "prior")?;
    definition_builder.br(merge.id())?;
    let folder = Reuse(ir.resolve(prior)?.as_erased());

    if matches!(cfg, Cfg::Open) {
        let mut builder = IrBuilder::with_folder(&mut layout, folder).try_position_at_end(merge)?;
        builder.with_position(|position| {
            assert!(matches!(
                position.int_add_with_flags(argument, 0i32, AddFlags::new(), "scoped"),
                Err(IrError::Builder(BuilderError::OperandUnavailable))
            ));
            Ok(())
        })?;
        let folded = builder.int_add(argument, 0i32, "folded")?;
        assert_eq!(folded, prior);
        builder.ret(folded)?;
    } else {
        let (block, _) = IrBuilder::at_end(&mut layout, merge)?.ret(argument)?;
        let anchor = block.placed_instructions()?.last().expect("return");
        let builder =
            IrBuilder::<_, _, _, i32>::with_folder(&mut layout, folder).position_before(anchor)?;
        let folded = builder.int_add(argument, 0i32, "folded");
        match cfg {
            Cfg::Dominates => assert_eq!(folded?, prior),
            Cfg::Bypasses => assert!(matches!(
                folded,
                Err(IrError::Builder(BuilderError::OperandUnavailable))
            )),
            Cfg::Open => unreachable!("open CFG was handled above"),
        }
    }

    let output = module.verify()?.to_string();
    assert!(!output.contains("%folded") && !output.contains("%scoped"));
    Ok(())
}

/// llvmkit-specific custom fold substitution. The LLVM semantic reference is
/// `llvm/lib/IR/Verifier.cpp::Verifier::verifyDominatesUse`.
#[test]
fn ordinary_folds_return_dominating_cross_block_values() -> IrResult<()> {
    check_substitute(Cfg::Dominates)
}

/// llvmkit-specific custom fold rejection backed by current CFG evidence.
/// The LLVM semantic reference is `llvm/lib/IR/Verifier.cpp::Verifier::verifyDominatesUse`.
#[test]
fn ordinary_folds_reject_proven_non_dominance() -> IrResult<()> {
    check_substitute(Cfg::Bypasses)
}

/// llvmkit-specific ordinary construction may defer verification for an open
/// CFG. The protected builder still requires evidence. See
/// `llvm/include/llvm/IR/IRBuilder.h::IRBuilderBase::CreateAdd`.
#[test]
fn ordinary_folds_preserve_the_substitute_when_dominance_is_unknown() -> IrResult<()> {
    check_substitute(Cfg::Open)
}

/// llvmkit-specific fold admission for LLVM's callbr dominance rule.
/// See `llvm/lib/IR/Dominators.cpp::DominatorTree::dominates` and the
/// semantics of callbr in `llvm/docs/LangRef.rst`.
#[test]
fn ordinary_folds_use_closed_cfg_evidence_for_callbr_results() -> IrResult<()> {
    for bypass in [false, true] {
        let mut module = Module::dynamic("custom-callbr-fold")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let function = ir.resolve(
            layout
                .globals()
                .add_typed_function::<i32, (bool,), _>("f", Linkage::External)?,
        )?;
        let (cond,) = function.params();
        let entry = function.append_basic_block(&mut layout, "entry")?;
        let definition = function.append_basic_block(&mut layout, "definition")?;
        let direct = function.append_basic_block(&mut layout, "direct")?;
        let indirect = function.append_basic_block(&mut layout, "indirect")?;
        let merge = function.append_basic_block(&mut layout, "merge")?;

        let branch = IrBuilder::at_end(&mut layout, entry)?;
        if bypass {
            branch.cond_br(cond, definition.id(), merge.id())?;
        } else {
            branch.br(definition.id())?;
        }
        let asm_ty = ir.function_type_no_parameters(ir.i32_type())?;
        let asm = layout.inline_asm(asm_ty, "", "=r,!i", InlineAsmOptions::new())?;
        let (_, callbr) = IrBuilder::at_end(&mut layout, definition)?
            .inline_asm_callbr::<i32, _, _, _, _, _, _>(
                asm,
                std::iter::empty::<Value<'_, DynBrand>>(),
                direct.id(),
                [indirect.id()],
                "value",
            )?;
        IrBuilder::at_end(&mut layout, direct)?.br(merge.id())?;
        IrBuilder::at_end(&mut layout, indirect)?.br(merge.id())?;
        let (merge, _) = IrBuilder::at_end(&mut layout, merge)?.ret(0i32)?;
        let prior = callbr.as_view().to_erased();
        let input: IntValue<'_, i32, DynBrand> = prior.try_into()?;
        let anchor = merge.placed_instructions()?.last().expect("return");
        let builder = IrBuilder::<_, _, _, i32>::with_folder(&mut layout, Reuse(prior))
            .position_before(anchor)?;
        let folded = builder.int_add(input, 0i32, "reuse");
        if bypass {
            assert!(matches!(
                folded,
                Err(IrError::Builder(BuilderError::OperandUnavailable))
            ));
        } else {
            assert_eq!(folded?, input.id());
        }
        module.verify()?;
    }
    Ok(())
}
