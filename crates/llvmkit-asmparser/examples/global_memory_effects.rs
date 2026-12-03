//! Report per-global effects of functions and their callees.
//! Run with `cargo run -p llvmkit-asmparser --example global_memory_effects`.

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::analysis::globals_mod_ref::{GlobalsModRefAnalysis, GlobalsModRefRead};
use llvmkit_ir::{Analyses, DynBrand, ModRefInfo, VerifiedRead, inspect_module, run_module_pass};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The sample IR has a direct call to @increment and an indirect call
    // through %callback. Every name below comes from that input.
    let module = parse_dynamic(include_str!("global_memory_effects.ll"))?.verify()?;
    let update = module
        .function_dyn("update")
        .expect("sample defines @update");
    let dispatch = module
        .function_dyn("dispatch")
        .expect("sample defines @dispatch");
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
        move |read: VerifiedRead<'_, DynBrand>, effects: GlobalsModRefRead<'_, DynBrand>| {
            let report = |function, global| {
                let description = match effects.result().global_mod_ref(function, global) {
                    Some(ModRefInfo::NoModRef) => "no effect",
                    Some(ModRefInfo::Ref) => "may read",
                    Some(ModRefInfo::Mod) => "may write",
                    Some(ModRefInfo::ModRef) => "may read and write",
                    None => "unknown",
                };
                let module = read.module();
                let function_name = module.view(function).name().expect("named sample function");
                let global_name = module.view(global).name().expect("named sample global");
                println!("@{function_name} on @{global_name}: {description}");
            };
            report(update, counter);
            report(update, untouched);
            report(update, published);
            report(dispatch, counter);
        },
    );
    run_module_pass(pass, module, &mut analyses)?;

    // Expected output. @update takes no arguments, so there is no incoming
    // pointer contribution to consider for this function.
    // @update on @counter: may read and write
    // @update on @untouched: no effect
    // @update on @published: unknown
    // @dispatch on @counter: unknown
    Ok(())
}
