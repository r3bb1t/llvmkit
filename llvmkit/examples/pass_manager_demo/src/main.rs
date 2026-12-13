//! Demonstrates the capability-graded single-pass driver `llvmkit-ir` ships
//! today:
//! - build IR with the typed `IrBuilder`
//! - run `InstSimplifyPass` and `dce()` through `run_function_pass`
//!   (each declares the `PatchBody` rung, so the driver downgrades the module to
//!   `Module<Unverified>` and the re-verify below is required by the type system)
//! - run the built-in `DominatorTreeAnalysis`
//! - run a read-only (`Inspect`) module pass through `run_module_pass`
//! - run a read-only (`Inspect`) function pass through `run_function_pass`
//!
//! Run with:
//!
//! ```text
//! cargo +1.96.0 run --locked -p pass_manager_demo
//! ```

use std::cell::RefCell;
use std::rc::Rc;

use llvmkit::ir::{
    Analyses, DominatorTreeAnalysis, Dominators, FunctionView, IntPredicate, IntValue, IrBuilder,
    IrError, LayoutToken, Linkage, Module, ModuleBrand, ModuleView, inspect_function,
    inspect_module, module_new, run_function_pass, run_module_pass,
};
use llvmkit::transforms::{InstSimplifyPass, dce};

fn report_function<B: ModuleBrand>(
    function: FunctionView<'_, B>,
    dominators: Dominators<'_, B>,
) -> Result<String, IrError> {
    let entry = function
        .entry_block()?
        .expect("demo function has an entry block");
    let merge = function
        .basic_blocks()?
        .find(|block| block.name().as_deref() == Some("merge"))
        .expect("demo function has a merge block");
    Ok(format!(
        "function_pass {} entry_dominates_merge={}",
        function.name().unwrap_or_default(),
        dominators.result().dominates_block(entry, merge)
    ))
}

pub fn build<B: ModuleBrand>(key: &mut LayoutToken<'_, B>) -> Result<(), IrError> {
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key
        .globals()
        .add_typed_function::<i32, (bool, i32, i32), _>("select_or_add", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(key, "entry")?;
    let then_bb = m.resolve(f)?.append_basic_block(key, "then")?;
    let else_bb = m.resolve(f)?.append_basic_block(key, "else")?;
    // `merge`'s single `i32` parameter is the diamond's head-phi: the `then`
    // and `else` arms carry their values in as block arguments below.
    let bwp = IrBuilder::new_for::<i32>(key);
    let (merge, params) =
        bwp.append_block_with_params(m.resolve(f)?.as_function(), &[i32_ty.as_type()], "merge")?;
    let then_label = then_bb.id();
    let else_label = else_bb.id();
    let merge_label = merge.id();

    let (cond, x, y) = m.resolve(f)?.params();

    IrBuilder::at_end(key, entry)?.cond_br(cond, then_label, else_label)?;

    let bt = IrBuilder::at_end(key, then_bb)?;
    let add_xy = bt.int_add(x, y, "add_xy")?;
    bt.br_with_args(merge_label, &[m.resolve(add_xy)?.as_erased()])?;

    let be = IrBuilder::at_end(key, else_bb)?;
    let sub_xy = be.int_sub(x, y, "sub_xy")?;
    be.br_with_args(merge_label, &[m.resolve(sub_xy)?.as_erased()])?;

    let bm = IrBuilder::at_end(key, merge)?;
    // `params[0]` is `merge`'s head-phi, seeded with `[ %add_xy, %then ]` and
    // `[ %sub_xy, %else ]` by the two block-argument branches above.
    let result: IntValue<'_, i32, _> = params[0].try_into()?;
    let is_zero = bm.int_cmp(IntPredicate::Eq, result, 0_i32, "is_zero")?;
    let selected = bm.select(is_zero, x, result, "selected")?;
    bm.ret(selected)?;
    Ok(())
}

pub fn run_demo<B: ModuleBrand>(m: Module<B>) -> Result<(String, String, String), IrError> {
    // Everything the drivers below are handed is an **id**: each `run_*_pass`
    // consumes the module token, so a handle minted here would be a borrow of a
    // token that is about to move. Ids survive the move; views are re-minted on
    // the far side against whichever module the run produced.
    let function = m
        .function_dyn("select_or_add")
        .expect("demo function is present");
    let entry = m
        .resolve(function)?
        .entry_block()?
        .expect("demo function has an entry block")
        .id();
    let merge = m
        .resolve(function)?
        .basic_blocks()?
        .find(|bb| bb.name().as_deref() == Some("merge"))
        .expect("demo function has a merge block")
        .id();

    // Mutating cleanup: `InstSimplifyPass` and `dce()` each use the
    // `PatchBody` rung, so `run_function_pass` downgrades the module to
    // `Module<Unverified>` and the re-verify between them is enforced by the
    // type system (D8), not convention.
    let mut analyses = Analyses::new();
    let simplified = run_function_pass(InstSimplifyPass, m.verify()?, function, &mut analyses)?;
    let cleaned = run_function_pass(dce(), simplified.verify()?, function, &mut analyses)?;
    let module = cleaned.verify()?;
    let cleaned_module_text = format!("{module}");

    // Register the direct query. The handler declares its own requirement
    // in the `Dominators` parameter and can reuse the cached result.
    analyses.register_function_analysis(DominatorTreeAnalysis);
    let dt =
        analyses.function_result::<DominatorTreeAnalysis, _>(module.analysis_read(), function)?;

    let lines = Rc::new(RefCell::new(vec![format!(
        "analysis entry_dominates_merge={}",
        dt.dominates_block(entry, merge)
    )]));

    let report_module = {
        let lines = Rc::clone(&lines);
        inspect_module(move |view: ModuleView<'_, B>| {
            lines
                .borrow_mut()
                .push(format!("module_pass functions={}", view.functions()?.len()));
            Ok::<(), IrError>(())
        })
    };
    let function_report = {
        let lines = Rc::clone(&lines);
        inspect_function(
            move |view: FunctionView<'_, B>, dominators: Dominators<'_, B>| {
                lines.borrow_mut().push(report_function(view, dominators)?);
                Ok::<(), IrError>(())
            },
        )
    };

    let module = run_module_pass(report_module, module, &mut analyses)?;
    let module = run_function_pass(function_report, module, function, &mut analyses)?;

    let report = lines.borrow().join("\n");
    let module_text = format!("{module}");
    Ok((cleaned_module_text, report, module_text))
}

/// The module is minted here rather than in `main` so `?` has a `Result` to
/// return to: `module_new!` is fallible (its brand is a registry key) and
/// `main` reports errors by hand.
fn emit() -> Result<(String, String, String), IrError> {
    let mut m = module_new!("pass_manager_demo")?;
    build(&mut m.layout_token())?;
    run_demo(m)
}

pub fn main() {
    let (cleaned_module_text, report, module_text) = match emit() {
        Ok(output) => output,
        Err(err) => {
            eprintln!("error: {err:?}");
            std::process::exit(1);
        }
    };

    println!("after scalar cleanup passes:");
    print!("{cleaned_module_text}");
    println!("{report}");
    print!("{module_text}");
}
