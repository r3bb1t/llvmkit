use llvmkit_ir::{
    Analyses, AttrIndex, AttrKind, Attribute, BlockId, Dyn, DynBrand, FnCx, FnReport, FunctionPass,
    InstructionView, IntPredicate, IntValueId, IrBuilder, IrResult, Linkage, Module, Ptr,
    ReshapeCfg, Verified, run_function_pass,
};

use super::{Output, debug_info};

struct CloneLoop {
    entry: BlockId<Dyn, DynBrand>,
    region: [BlockId<Dyn, DynBrand>; 2],
    condition: IntValueId<bool, DynBrand>,
}

impl FunctionPass<DynBrand> for CloneLoop {
    type Access = ReshapeCfg;
    type Requires = ();
    const NAME: &'static str = "clone-loop";

    fn run<'edit, 'context>(
        &mut self,
        context: FnCx<'edit, '_, 'context, DynBrand, ReshapeCfg, ()>,
    ) -> IrResult<FnReport<DynBrand>>
    where
        'context: 'edit,
    {
        let mut editor = context.mutate();
        // True enters the clone and false enters the original loop.
        editor.clone_computation_region(&self.region, self.entry, self.condition, ".clone")?;
        Ok(editor.done())
    }
}

pub(super) fn run(output: Output) -> IrResult<Module<DynBrand, Verified>> {
    let mut module = Module::dynamic("clone-loop")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    layout.set_source_filename(debug_info::SOURCE_FILE)?;

    let main = layout
        .globals()
        .add_typed_function::<i32, (i32, Ptr), _>("main", Linkage::External)?;
    let (argc, argv) = ir.resolve(main)?.params();
    argc.set_name(&mut layout, "argc")?;
    argv.set_name(&mut layout, "argv")?;
    let function = ir.resolve(main)?.as_function();
    layout
        .globals()
        .edit_function(function.id())?
        .add_attribute(
            AttrIndex::Param(0),
            Attribute::enum_attr(AttrKind::NoUndef).expect("noundef is an enum attribute"),
        )?;
    let debug = debug_info::LoopDebugInfo::new(&mut layout, function)?;

    let entry = function.append_basic_block(&mut layout, "entry")?;
    let entry_id = entry.id().as_dyn();
    let (header, (counter,)) = IrBuilder::new_for::<i32>(&mut layout)
        .append_block_typed::<(i32,), _, _>(function, "header")?;
    counter.set_name(&mut layout, "counter")?;
    let header_id = header.id().as_dyn();
    let header_label = ir.resolve(header.id())?;
    let body = function.append_basic_block(&mut layout, "body")?;
    let body_id = body.id().as_dyn();
    let (exit, (result,)) = IrBuilder::new_for::<i32>(&mut layout)
        .append_block_typed::<(i32,), _, _>(function, "exit")?;
    result.set_name(&mut layout, "result")?;

    let builder = entry.builder(&mut layout)?;
    let condition = builder.trunc(argc, ir.bool_type(), "choose_clone")?;
    let (_, branch) = builder.br_call(header.call((argc,)))?;
    debug.attach_location(&mut layout, &branch.as_view())?;

    let (_, branch) = header.builder(&mut layout)?.br(body.id())?;
    debug.attach_location(&mut layout, &branch.as_view())?;

    let builder = body.builder(&mut layout)?;
    let next = builder.int_add(counter, 1_i32, "next")?;
    let again = builder.int_cmp(IntPredicate::Ult, next, 4_i32, "again")?;
    let next_view = InstructionView::try_from(ir.resolve(next)?.as_erased())?;
    let comparison = InstructionView::try_from(ir.resolve(again)?.as_erased())?;
    let (_, branch) =
        builder.cond_br_call(again, header_label.call((next,)), exit.call((next,)))?;
    debug.attach_location(&mut layout, &next_view)?;
    debug.attach_location(&mut layout, &comparison)?;
    debug.record_next(&mut layout, &comparison, ir.resolve(next)?.as_erased().id())?;
    debug.attach_location(&mut layout, &branch.as_view())?;

    let (_, return_instruction) = exit.builder(&mut layout)?.ret(result)?;
    debug.attach_location(&mut layout, &return_instruction.as_view())?;

    let pass = CloneLoop {
        entry: entry_id,
        region: [header_id, body_id],
        condition,
    };
    let module = module.verify()?;
    if output == Output::Before {
        return Ok(module);
    }
    run_function_pass(pass, module, main.as_function(), &mut Analyses::new())?.verify()
}
