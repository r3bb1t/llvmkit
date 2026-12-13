//! Report per-global effects of functions and their callees.
//! Run with `cargo +1.96.0 run --locked -p global_memory_effects`.

use llvmkit::asmparser::{ParseError, parse_dynamic};
use llvmkit::ir::{
    AAResults, Analyses, DynBrand, GlobalsModRefAnalysis, GlobalsModRefRead, IrError, IrResult,
    ModRefInfo, VerifiedRead, inspect_module, run_module_pass,
};

#[derive(Debug, thiserror::Error)]
enum ExampleError {
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error(transparent)]
    Ir(#[from] IrError),
}

fn main() -> Result<(), ExampleError> {
    // The sample IR has a direct call to @increment and an indirect call
    // through %callback. Every name below comes from that input.
    let module = parse_dynamic(include_str!("../fixtures/global_memory_effects.ll"))?.verify()?;
    let update = module
        .function::<()>("update")?
        .expect("sample defines @update");
    let increment = module
        .function::<()>("increment")?
        .expect("sample defines @increment");
    let dispatch = module
        .function::<()>("dispatch")?
        .expect("sample defines @dispatch");
    let read_untouched = module
        .function::<i32>("read_untouched")?
        .expect("sample defines @read_untouched");
    let counter = module.global("counter").expect("sample defines @counter");
    let untouched = module
        .global("untouched")
        .expect("sample defines @untouched");
    let published = module
        .global("published")
        .expect("sample defines @published");

    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);

    // The handler parameter tells the pass driver which analysis to fetch.
    // The closure captures storable IDs. Its analysis view is read-only and
    // lives for the duration of this handler invocation.
    let pass = inspect_module(
        move |read: VerifiedRead<'_, DynBrand>,
              effects: GlobalsModRefRead<'_, DynBrand>|
              -> IrResult<()> {
            let report = |function, global| -> IrResult<()> {
                let description = match effects.result().global_mod_ref(function, global)? {
                    Some(ModRefInfo::NoModRef) => "no effect",
                    Some(ModRefInfo::Ref) => "may read",
                    Some(ModRefInfo::Mod) => "may write",
                    Some(ModRefInfo::ModRef) => "may read and write",
                    None => "unknown",
                };
                let module = read.module();
                let function_name = module
                    .resolve(function)?
                    .name()
                    .expect("named sample function");
                let global_name = module.resolve(global)?.name().expect("named sample global");
                println!("@{function_name} on @{global_name}: {description}");
                Ok(())
            };
            report(update, counter)?;
            report(update, untouched)?;
            report(update, published)?;
            report(dispatch, counter)?;

            // Ask about one call and one concrete access. Read the location
            // from the load of @counter and the call from @update's body.
            let module = read.module();
            let counter_load = module
                .resolve(increment)?
                .entry_block()?
                .expect("increment has a body")
                .instructions()?
                .next()
                .expect("load");
            let update_call = module
                .resolve(update)?
                .entry_block()?
                .expect("update has a body")
                .instructions()?
                .next()
                .expect("call");
            let counter_load = read.memory_instruction(counter_load)?;
            let counter_location = counter_load
                .single_access_location()
                .expect("load location");
            let update_call = read.memory_instruction(update_call)?;
            let call_effect = effects
                .call_mod_ref(&update_call, &counter_location)?
                .expect("call instruction");
            println!("@update's call to @increment on @counter: {call_effect:?}");

            // A pass checking whether a call clobbers a load can ask the
            // normal function AA query. The module input supplies GlobalsModRef
            // only for this read, so its facts cannot live across an edit.
            let alias = AAResults::with_basic_aa(&read, read_untouched.as_dyn())?
                .with_globals_mod_ref(&effects)?;
            let body = module
                .resolve(read_untouched)?
                .entry_block()?
                .expect("function body");
            let mut instructions = body.instructions()?;
            let call = alias.memory_instruction(instructions.next().expect("call"))?;
            let load = alias.memory_instruction(instructions.next().expect("load"))?;
            let location = load.single_access_location().expect("load location");
            let call_effect = alias.mod_ref_at(&call, &location)?;
            println!("@read_untouched's call to @increment on @untouched: {call_effect:?}");
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;

    // Expected output. @update takes no arguments, so there is no incoming
    // pointer contribution to consider for this function.
    // @update on @counter: may read and write
    // @update on @untouched: no effect
    // @update on @published: unknown
    // @dispatch on @counter: unknown
    // @update's call to @increment on @counter: ModRef
    // @read_untouched's call to @increment on @untouched: NoModRef
    Ok(())
}
