use llvmkit_ir::{
    BinaryOpcode, BuilderError, DynBrand, IrBuilder, IrBuilderFolder, IrError, IrResult, Linkage,
    Module, NoFolder, OverflowFlags, Value,
};

struct Reuse<'context>(Value<'context, DynBrand>);

impl<'context> IrBuilderFolder<'context, DynBrand> for Reuse<'context> {
    fn fold_no_wrap_bin_op_dyn(
        &self,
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
    let mut module = Module::dynamic("custom-fold");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.view(ir.add_typed_function::<i32, (i32,), _>("f", Linkage::External)?);
    let (argument,) = function.params();
    let entry = function.append_basic_block(ir, "entry");
    let definition = function.append_basic_block(ir, "definition");
    let merge = function.append_basic_block(ir, "merge");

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
    let folder = Reuse(ir.view(prior).as_erased());

    if matches!(cfg, Cfg::Open) {
        let mut builder = IrBuilder::with_folder(&mut layout, folder).try_position_at_end(merge)?;
        builder.with_position(|position| {
            assert!(matches!(
                position.int_add(argument, 0i32, "scoped"),
                Err(IrError::Builder(BuilderError::OperandUnavailable))
            ));
            Ok(())
        })?;
        let folded = builder.int_add(argument, 0i32, "folded")?;
        assert_eq!(folded, prior);
        builder.ret(folded)?;
    } else {
        let (block, _) = IrBuilder::at_end(&mut layout, merge)?.ret(argument)?;
        let anchor = block.placed_instructions().last().expect("return");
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
