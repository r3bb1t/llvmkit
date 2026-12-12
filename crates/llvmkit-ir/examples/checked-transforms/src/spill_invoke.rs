use llvmkit_ir::{
    Analyses, AttrIndex, AttrKind, Attribute, BlockId, Dyn, DynBrand, FnCx, FnReport, FunctionPass,
    InstructionKind, InstructionView, IntValue, IntValueId, IrBuilder, IrResult, Linkage, Module,
    Ptr, ReshapeCfg, Verified, run_function_pass,
};

use super::Output;

struct SpillInvoke {
    call: BlockId<Dyn, DynBrand>,
    normal: BlockId<Dyn, DynBrand>,
    value: IntValueId<i32, DynBrand>,
    result: IntValueId<i32, DynBrand>,
}

impl FunctionPass<DynBrand> for SpillInvoke {
    type Access = ReshapeCfg;
    type Requires = ();
    const NAME: &'static str = "spill-invoke";

    fn run<'edit, 'context>(
        &mut self,
        context: FnCx<'edit, '_, 'context, DynBrand, ReshapeCfg, ()>,
    ) -> IrResult<FnReport<DynBrand>>
    where
        'context: 'edit,
    {
        let mut editor = context.mutate();
        let function = editor.function();
        let value = editor.module().resolve(self.value)?;
        let result = editor.module().resolve(self.result)?;
        let phi = InstructionView::try_from(result.as_erased())?;
        let Some(InstructionKind::Phi(phi)) = phi.kind() else {
            unreachable!("the join's block parameter is a PHI");
        };
        let entry = function.entry_block().expect("sample entry block");
        let anchor = entry.first_insertion_anchor().expect("entry terminator");
        let slot = editor
            .builder_before(anchor)?
            .typed_alloca::<i32, _>("spill")?;

        // The invoke result becomes available on its normal edge.
        let edge = editor.edit_invoke(self.call)?.split_normal("normal.edge")?;
        let forwarding = function
            .basic_blocks()
            .find(|block| block.id() == edge)
            .expect("split created a forwarding block");
        let anchor = forwarding
            .first_insertion_anchor()
            .expect("forwarding branch");
        let builder = editor.builder_before(anchor)?;
        builder.typed_store(value, slot)?;
        let reload = builder.typed_load(slot, "reload")?;

        // The forwarding block dominates %normal. The bypass input is 7.
        editor.replace_phi_incoming_erased(
            &phi,
            self.normal,
            value.as_erased().id(),
            reload.as_erased().id(),
        )?;
        Ok(editor.done())
    }
}

pub(super) fn run(output: Output) -> IrResult<Module<DynBrand, Verified>> {
    let mut module = Module::dynamic("spill-invoke");
    let mut layout = module.layout_token();
    let ir = layout.module();
    layout.set_source_filename("spill-invoke")?;

    let callee = layout
        .globals()
        .add_typed_function::<i32, (i32,), _>("callee", Linkage::Internal)?;
    let callee = ir.resolve(callee)?;
    layout
        .globals()
        .edit_function(callee.as_function().id())?
        .add_attribute(
            AttrIndex::Function,
            Attribute::enum_attr(AttrKind::NoUnwind).expect("nounwind is an enum attribute"),
        )?;
    let (input,) = callee.params();
    input.set_name(&mut layout, "input")?;
    let builder = callee
        .as_function()
        .append_basic_block(&mut layout, "entry")?
        .builder(&mut layout)?;
    let sum = builder.int_add(input, 2_i32, "sum")?;
    builder.ret(sum)?;

    let personality = layout
        .globals()
        .add_typed_varargs_function::<i32, (), _>("personality", Linkage::Internal)?;
    let personality = ir.resolve(personality)?.as_function();
    personality
        .append_basic_block(&mut layout, "entry")?
        .builder(&mut layout)?
        .ret(0_i32)?;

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
        .set_personality_fn(personality.as_global_constant_ptr())?;

    let entry = function.append_basic_block(&mut layout, "entry")?;
    let (call, ()) =
        IrBuilder::new_for::<i32>(&mut layout).append_block_typed::<(), _, _>(function, "call")?;
    let call_id = call.id().as_dyn();
    let normal = function.append_basic_block(&mut layout, "normal")?;
    let normal_id = normal.id();
    let unwind = function.append_basic_block(&mut layout, "unwind")?;
    let unwind_id = unwind.id();
    let (join, (result,)) = IrBuilder::new_for::<i32>(&mut layout)
        .append_block_typed::<(i32,), _, _>(function, "join")?;
    result.set_name(&mut layout, "result")?;

    let builder = entry.builder(&mut layout)?;
    let condition = builder.trunc(argc, ir.bool_type(), "take_call")?;
    builder.cond_br_call(condition, call.call(()), join.call((7_i32,)))?;

    let (_, invoke) =
        call.builder(&mut layout)?
            .invoke(callee, (argc,), normal_id, unwind_id, "value")?;
    let value = IntValue::<i32, _, _>::try_from(invoke.to_erased())?;
    normal.builder(&mut layout)?.br_call(join.call((value,)))?;
    join.builder(&mut layout)?.ret(result)?;

    let exception_type =
        ir.struct_type([ir.ptr_type_in::<0>().as_type(), ir.i32_type().as_type()])?;
    let builder = unwind.builder(&mut layout)?;
    builder
        .landingpad(exception_type.as_type(), true, "exception")?
        .finish();
    builder.ret(99_i32)?;

    let pass = SpillInvoke {
        call: call_id,
        normal: normal_id.as_dyn(),
        value: value.id(),
        result: result.id(),
    };
    let module = module.verify()?;
    if output == Output::Before {
        return Ok(module);
    }

    run_function_pass(pass, module, main.as_function(), &mut Analyses::new())?.verify()
}
