//! Request alias analysis and dominators through typed pass parameters.
//!
//! Run with:
//!
//! ```text
//! cargo +1.96.0 run -p llvmkit-ir --example authored_pass
//! ```
//!
//! The report lists each access in program order. `Mod` marks a write and
//! `Ref` marks a read. Each access uses four bytes. `NoAlias` compares the
//! two stores, and `MustAlias` compares the second store with the load.
//!
//! The module pass adds `@marker` before the example prints this LLVM IR:
//!
//! ```text
//! ; ModuleID = 'authored-pass-demo'
//!
//! @marker = global i32 0
//!
//! define i32 @f() {
//! entry:
//!   %slots = alloca [2 x i32], align 4
//!   %second = getelementptr inbounds i32, ptr %slots, i32 1
//!   store i32 1, ptr %slots, align 4
//!   store i32 2, ptr %second, align 4
//!   %value = load i32, ptr %second, align 4
//!   ret i32 %value
//! }
//! ```

use llvmkit_ir::{
    AAResults, Analyses, Dominators, FunctionView, IrBuilder, IrResult, Linkage, ModuleBrand,
    ModuleEditor, ModuleView, inspect_function, inspect_then_rewrite, module_new,
    run_function_pass, run_module_pass,
};

// The pass runner supplies both analyses for the current verified function.
fn report_memory<'read, B: ModuleBrand>(
    function: FunctionView<'read, B>,
    dominators: Dominators<'read, B>,
    alias: AAResults<'read, B>,
) -> IrResult<()> {
    let mut previous = None;
    for block in function.basic_blocks() {
        if !dominators.result().is_reachable_from_entry(block) {
            continue;
        }
        for instruction in block.instructions() {
            let memory = alias.memory_instruction(instruction)?;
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

    // The allocation starts at the first i32. GEP advances one i32 to the
    // second element, so the two stores touch adjacent byte ranges (NoAlias).
    let array_type = context.array_type_n::<i32, 2>();
    let first = builder.alloca(array_type, "slots")?;
    let index = context.i32_type().const_int(1_u32).as_dyn();
    let second = builder.inbounds_gep(context.i32_type(), first, [index], "second")?;
    builder.store(context.i32_type().const_int(1_u32), first)?;
    builder.store(context.i32_type().const_int(2_u32), second)?;
    // The load starts where the second store starts (MustAlias).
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
    // The inspection returns the missing name, and the editor adds that global
    // in the next phase. Verify the edited module before printing it.
    let rewritten = run_module_pass(
        inspect_then_rewrite(missing_marker, add_marker),
        verified,
        &mut analyses,
    )?;
    println!("{}", rewritten.verify()?);
    Ok(())
}
