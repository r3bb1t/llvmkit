//! Request alias analysis and dominators through typed pass parameters, then
//! use MemorySSA to remove a redundant load.
//!
//! Run with:
//!
//! ```text
//! cargo +1.96.0 run --locked -p authored_pass
//! ```
//!
//! The report lists each access in program order. `Mod` marks a write and
//! `Ref` marks a read. Each access uses four bytes. `NoAlias` appears when
//! adjacent accesses target different array elements, and `MustAlias` when
//! they start at the same address.
//!
//! The second load from `%slots` is redundant. The intervening store is to
//! `%second`, so MemorySSA finds the same clobber for both loads. The
//! module pass then adds `@marker`. The final LLVM IR is:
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
//!   %first_value = load i32, ptr %slots, align 4
//!   store i32 2, ptr %second, align 4
//!   %value = load i32, ptr %second, align 4
//!   %sum = add i32 %first_value, %value
//!   ret i32 %sum
//! }
//! ```

use llvmkit::ir::{
    AAResults, Analyses, Dominators, FunctionView, IrBuilder, IrResult, Linkage, ModuleBrand,
    ModuleEditor, ModuleView, function_pipeline, inspect_function, inspect_then_rewrite,
    module_new, run_module_pass, verify_memory_ssa,
};
use llvmkit::transforms::eliminate_redundant_loads;

// The pass runner supplies both analyses for the current verified function.
fn report_memory<'read, B: ModuleBrand>(
    function: FunctionView<'read, B>,
    dominators: Dominators<'read, B>,
    alias: AAResults<'read, B>,
) -> IrResult<()> {
    let mut previous = None;
    for block in function.basic_blocks()? {
        if !dominators.result().is_reachable_from_entry(block) {
            continue;
        }
        for instruction in block.instructions()? {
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

fn missing_marker<B: ModuleBrand>(module: ModuleView<'_, B>) -> IrResult<Option<&'static str>> {
    let marker = "marker";
    let present = module
        .globals()?
        .any(|global| global.name().as_deref() == Some(marker));
    Ok((!present).then_some(marker))
}

fn add_marker<B: ModuleBrand>(editor: &mut ModuleEditor<'_, B>, marker: &str) -> IrResult<()> {
    editor.globals().add_global(marker, 0i32)?;
    Ok(())
}

fn main() -> IrResult<()> {
    let mut module = module_new!("authored-pass-demo")?;
    let mut layout = module.layout_token();
    let context = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<i32, (), _>("f", Linkage::External)?;
    let entry = context
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;

    // The allocation starts at the first i32. GEP advances one i32 to the
    // second element, so the two stores touch adjacent byte ranges (NoAlias).
    let array_type = context.array_type_n::<i32, 2>();
    let first = builder.alloca(array_type, "slots")?;
    let index = context.i32_type().const_int(1_u32).as_dyn();
    let second = builder.inbounds_gep(context.i32_type(), first, [index], "second")?;
    builder.store(context.i32_type().const_int(1_u32), first)?;
    builder.int_load::<i32, _, _>(first, "first_value")?;
    builder.store(context.i32_type().const_int(2_u32), second)?;
    // The load starts where the second store starts (MustAlias).
    let value = builder.int_load::<i32, _, _>(second, "value")?;
    // Both loads of the first slot reach the same store. The second load
    // can reuse first_value even though a store occurred in between.
    let repeated = builder.int_load::<i32, _, _>(first, "repeated")?;
    let sum = builder.int_add::<i32, _, _, _>(repeated, value, "sum")?;
    builder.ret(sum)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let mut pipeline = function_pipeline((
        inspect_function(report_memory),
        eliminate_redundant_loads(),
        // The body edit invalidates MemorySSA, so verification gets a fresh graph.
        verify_memory_ssa(),
    ));
    let verified = pipeline
        .run(verified, function.as_function(), &mut analyses)?
        .verify()?;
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
