//! Spill a parsed invoke result on its normal edge and reload it for a PHI.
//! Run with `cargo +1.96.0 run -p llvmkit --example spill_invoke_result`.

use llvmkit::ir::{
    Analyses, DynBrand, FunctionPhases, InstructionKind, IrResult, Module, Verified,
    iterative_function, run_function_pass,
};

pub const INPUT: &str = include_str!("spill_invoke_result.ll");

pub fn transform(module: Module<DynBrand, Verified>) -> IrResult<Module<DynBrand, Verified>> {
    let function = module.function_dyn("main").expect("sample defines @main");
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let entry = function.entry_block().expect("sample entry block");
            let block = |name| {
                function
                    .basic_blocks()
                    .find(|block| block.name().as_deref() == Some(name))
                    .expect("named sample block")
            };
            let call = block("call");
            let join = block("join");
            let invoke = call.instructions().next_back().expect("sample invoke");
            let value = invoke.to_erased().id();

            let slot = editor
                .builder_before(
                    entry
                        .first_insertion_anchor()
                        .expect("entry insertion point"),
                )?
                .alloca(invoke.ty(), "spill")?;

            // The invoke result becomes available on this edge. The editor
            // moves the corresponding PHI predecessor to the new block.
            let normal_edge = editor.edit_invoke(call.id())?.split_normal("normal.edge")?;
            let forwarding_block = function
                .basic_blocks()
                .find(|block| block.id() == normal_edge)
                .expect("split created a forwarding block");
            let anchor = forwarding_block
                .first_insertion_anchor()
                .expect("forwarding branch");
            let builder = editor.builder_before(anchor)?;
            builder.store(value, slot)?;
            let reload = builder.load(invoke.ty(), slot, "reload")?;

            let phi = join.instructions().next().expect("join instruction");
            let Some(InstructionKind::Phi(phi)) = phi.kind() else {
                unreachable!("sample join starts with a PHI");
            };
            editor.replace_phi_incoming_erased(&phi, normal_edge, value, reload)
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
