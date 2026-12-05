//! Clone a parsed loop and remap its PHIs and direct debug values.
//! Run with `cargo +1.96.0 run -p llvmkit --example clone_loop_region`.

use llvmkit::ir::{
    Analyses, DynBrand, FunctionPhases, IntValue, IrResult, Module, Verified, iterative_function,
    run_function_pass,
};

pub const INPUT: &str = include_str!("clone_loop_region.ll");

pub fn transform(module: Module<DynBrand, Verified>) -> IrResult<Module<DynBrand, Verified>> {
    let function = module.function_dyn("main").expect("sample defines @main");
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let block = |name| {
                function
                    .basic_blocks()
                    .find(|block| block.name().as_deref() == Some(name))
                    .expect("named sample block")
            };
            let entry = function.entry_block().expect("sample entry block");
            let choice = entry.instructions().next().expect("sample trunc");
            let choice = IntValue::<bool, _, _>::try_from(choice.to_erased())?.id();

            // True enters the clone and false enters the original loop.
            // The input's defined %argc selects between identical computations.
            editor.clone_computation_region(
                &[block("header").id(), block("body").id()],
                entry.id(),
                choice,
                ".clone",
            )?;
            Ok(())
        })
    });
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()
}

#[cfg(not(test))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let module = llvmkit::asmparser::parse_dynamic(INPUT)?.verify()?;
    print!("{}", transform(module)?);
    Ok(())
}
