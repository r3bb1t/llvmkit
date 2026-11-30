//! End-to-end demo of typed function and module handlers.
//!
//! The function handler requests its dominator tree as a parameter. The module
//! handler inspects the module before it receives a rewrite capability.
//!
//! Run with:
//!
//! ```text
//! cargo run -p llvmkit-ir --example authored_pass
//! ```

use std::cell::Cell;

use llvmkit_ir::{
    Analyses, Dominators, FunctionView, IrBuilder, IrError, IrResult, Linkage, Module, ModuleBrand,
    ModuleEditor, ModuleView, Unverified, Verified, inspect_function, inspect_then_rewrite,
    module_new, run_function_pass, run_module_pass,
};

fn needs_marker<B: ModuleBrand>(module: ModuleView<'_, B>) -> Option<()> {
    (!module
        .globals()
        .any(|global| global.name().as_deref() == Some("marker")))
    .then_some(())
}

fn add_marker<B: ModuleBrand>(editor: &mut ModuleEditor<'_, B>, (): ()) -> IrResult<()> {
    editor.module_mut().add_global("marker", 0i32)?;
    Ok(())
}

fn main() -> Result<(), IrError> {
    let mut module = module_new!("authored-pass-demo")?;
    let mut key = module.layout_token();
    let m = key.module();
    // Build `i32 @f()` returning a constant. `add_typed_function` is the
    // typed primary: the turbofish `<i32, ()>` *is* the schema (return
    // `i32`, no parameters) — no separately built `FunctionType`.
    let i32_ty = m.i32_type();
    let f = m.add_typed_function::<i32, (), _>("f", Linkage::External)?;
    let entry = m.view(f).append_basic_block(m, "entry");
    let b = IrBuilder::at_end(&mut key, entry)?;
    b.ret(i32_ty.const_int(1_u32))?;

    let verified = module.verify()?;

    // The `Inspect` function pass keeps the module verified (compile-time
    // half of the guarantee is the explicit `Verified` binding).
    let reachable = Cell::new(false);
    let mut analyses = Analyses::new();
    let check_entry = |function: FunctionView<'_, _>, dominators: Dominators<'_, _>| {
        reachable.set(
            function
                .entry_block()
                .is_some_and(|entry| dominators.result().is_reachable_from_entry(entry)),
        );
    };
    // The driver names the function by **id**: it consumes the module token,
    // and a view would be a borrow of the very token being moved.
    // `as_function` drops the parameter schema without touching the module.
    let verified: Module<_, Verified> = run_function_pass(
        inspect_function(check_entry),
        verified,
        f.as_function(),
        &mut analyses,
    )?;
    println!("entry-reachable = {}", reachable.get());

    // The `RewriteModule` module pass downgrades to `Unverified`.
    let rewritten: Module<_, Unverified> = run_module_pass(
        inspect_then_rewrite(needs_marker, add_marker),
        verified,
        &mut analyses,
    )?;
    println!(
        "globals after add-marker-global = {}",
        rewritten.globals().len()
    );

    let reverified = rewritten.verify()?;
    println!("re-verified module:\n{reverified}");
    Ok(())
}
