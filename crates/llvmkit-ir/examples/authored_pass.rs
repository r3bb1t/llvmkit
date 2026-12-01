//! End-to-end demo of typed function and module handlers.
//!
//! Function parameters request dominators and a verified read. The handler
//! prints `NoAlias` for stores to separate allocations and `MustAlias` for a
//! store followed by a load from the same allocation. The module handler
//! inspects the module before it receives a rewrite capability.
//!
//! Run with:
//!
//! ```text
//! cargo +1.96.0 run -p llvmkit-ir --example authored_pass
//! ```

use llvmkit_ir::{
    AAResults, Analyses, Dominators, FunctionView, IrBuilder, IrResult, Linkage, ModuleBrand,
    ModuleEditor, ModuleView, VerifiedRead, inspect_function, inspect_then_rewrite, module_new,
    run_function_pass, run_module_pass,
};

fn report_memory<'read, B: ModuleBrand>(
    function: FunctionView<'read, B>,
    dominators: Dominators<'read, B>,
    read: VerifiedRead<'read, B>,
) -> IrResult<()> {
    let alias = AAResults::with_basic_aa(&read, function.id())?;
    let mut previous = None;
    for block in function.basic_blocks() {
        if !dominators.result().is_reachable_from_entry(block) {
            continue;
        }
        for instruction in block.instructions() {
            let memory = read.memory_instruction(instruction)?;
            if let Some(location) = memory.single_access_location() {
                let effects = alias.mod_ref(&memory)?;
                println!(
                    "{:?}: {effects:?}, {:?}",
                    instruction.opcode(),
                    location.size()
                );
                if let Some(prior) = &previous {
                    println!(
                        "  Alias with the prior access: {}",
                        alias.alias(prior, &location)?
                    );
                }
                previous = Some(location);
            }
        }
    }
    Ok(())
}

fn missing_marker<B: ModuleBrand>(module: ModuleView<'_, B>) -> Option<&'static str> {
    let marker = "marker";
    (!module
        .globals()
        .any(|global| global.name().as_deref() == Some(marker)))
    .then_some(marker)
}

fn add_marker<B: ModuleBrand>(editor: &mut ModuleEditor<'_, B>, marker: &str) -> IrResult<()> {
    editor.module_mut().add_global(marker, 0i32)?;
    Ok(())
}

fn main() -> IrResult<()> {
    let mut module = module_new!("authored-pass-demo")?;
    let mut layout = module.layout_token();
    let context = layout.module();
    let function = context.add_typed_function::<i32, (), _>("f", Linkage::External)?;
    let entry = context.view(function).append_basic_block(context, "entry");
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let first = builder.alloca(context.i32_type(), "first")?;
    let second = builder.alloca(context.i32_type(), "second")?;
    builder.store(context.i32_type().const_int(1_u32), first)?;
    builder.store(context.i32_type().const_int(2_u32), second)?;
    let value = builder.int_load::<i32, _, _>(second, "value")?;
    builder.ret(value)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let verified = run_function_pass(
        inspect_function(report_memory),
        verified,
        function.as_function(),
        &mut analyses,
    )?;
    let rewritten = run_module_pass(
        inspect_then_rewrite(missing_marker, add_marker),
        verified,
        &mut analyses,
    )?;
    println!("{}", rewritten.verify()?);
    Ok(())
}
