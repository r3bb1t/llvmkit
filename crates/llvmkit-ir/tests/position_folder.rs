use std::cell::Cell;

use llvmkit_ir::{
    AddFlags, BinaryOpcode, DynBrand, IntPredicate, IntValue, IntWidth, IrBuilder, IrBuilderFolder,
    IrResult, Linkage, Module, OverflowFlags,
};

struct TypedFolder<'count>(&'count Cell<usize>);

impl<'context> IrBuilderFolder<'context, DynBrand> for TypedFolder<'_> {
    fn fold_int_bin_op_no_wrap<W: IntWidth>(
        &self,
        _: llvmkit_ir::FoldWriter<'_, DynBrand>,
        opcode: BinaryOpcode,
        lhs: IntValue<'context, W, DynBrand>,
        _: IntValue<'context, W, DynBrand>,
        flags: OverflowFlags,
    ) -> IrResult<Option<IntValue<'context, W, DynBrand>>> {
        assert_eq!(opcode, BinaryOpcode::Add);
        assert!(flags.has_nsw());
        self.0.set(self.0.get() + 1);
        Ok(Some(lhs))
    }

    fn fold_int_cmp<W: IntWidth>(
        &self,
        _: llvmkit_ir::FoldWriter<'_, DynBrand>,
        predicate: IntPredicate,
        _: IntValue<'context, W, DynBrand>,
        _: IntValue<'context, W, DynBrand>,
    ) -> IrResult<Option<IntValue<'context, bool, DynBrand>>> {
        assert_eq!(predicate, IntPredicate::Eq);
        self.0.set(self.0.get() + 1);
        Ok(None)
    }
}

/// llvmkit-specific typed dispatch across a layout loan. Upstream selects the
/// operation hooks in `llvm/include/llvm/IR/IRBuilder.h::IRBuilderBase::CreateAdd`
/// and `IRBuilderBase::CreateICmp`.
#[test]
fn ordinary_and_protected_emission_use_the_original_typed_hooks() -> IrResult<()> {
    let mut module = Module::dynamic("typed-folder")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.resolve(
        layout
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?,
    )?;
    let (param,) = function.params();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let calls = Cell::new(0);
    let mut builder =
        IrBuilder::with_folder(&mut layout, TypedFolder(&calls)).try_position_at_end(entry)?;
    let folded = builder.int_add_with_flags(param, 0i32, AddFlags::new().nsw(), "sum")?;
    assert_eq!(folded, param.id());
    builder.icmp_eq(folded, param, "ordinary")?;
    assert_eq!(calls.get(), 2);
    builder.with_position(|position| {
        let param = position.available_value(param.id())?;
        let folded = position.int_add_with_flags(param, 0i32, AddFlags::new().nsw(), "sum")?;
        assert_eq!(folded.id(), param.id());
        position.icmp_eq(folded, param, "protected")?;
        Ok(())
    })?;
    assert_eq!(calls.get(), 4);
    builder.ret(folded)?;
    let output = module.verify()?.to_string();
    assert!(!output.contains("%sum"));
    Ok(())
}
