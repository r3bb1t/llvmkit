//! Auto-SSA twin of `examples/factorial/src/main.rs`: the SAME factorial loop,
//! built through [`SsaBuilder`]'s Braun on-the-fly SSA layer instead of
//! the block-parameter head-phis and `cond_br_with_args` block arguments
//! the manual example authors by hand. Byte-parity locked
//! against the manual example by `tests/factorial_auto_ssa_example.rs`
//! (see that file for why this is the flagship D11 example-lock).
//!
//! Target IR -- IDENTICAL to `examples/factorial/src/main.rs`'s:
//!
//! ```llvm
//! ; ModuleID = 'factorial'
//!
//! define i32 @factorial(i32 %n) {
//! entry:
//!   %is_zero = icmp eq i32 %n, 0
//!   br i1 %is_zero, label %base, label %loop
//!
//! base:                                             ; preds = %entry
//!   ret i32 1
//!
//! loop:                                             ; preds = %loop, %entry
//!   %acc = phi i32 [ 1, %entry ], [ %next_acc, %loop ]
//!   %i = phi i32 [ %n, %entry ], [ %next_i, %loop ]
//!   %next_acc = mul i32 %acc, %i
//!   %next_i = sub i32 %i, 1
//!   %done = icmp eq i32 %next_i, 0
//!   br i1 %done, label %exit, label %loop
//!
//! exit:                                             ; preds = %loop
//!   ret i32 %next_acc
//! }
//! ```
//!
//! Exercises:
//! - `SsaBuilder::for_function` + `create_block`/`declare_int_var`.
//! - `def_int_var`/`use_int_var` reading and writing typed variables as
//!   if they were mutable locals -- no explicit phi construction.
//! - The phi RESULT names (`acc`, `i`) come from the declared variable
//!   names, matching the names the manual example gives its `loop`
//!   block's parameters (`append_block_with_named_params`) exactly.
//! - Reading `acc`/`i` in `loop` BEFORE that block's own back-edge is
//!   recorded creates Braun's "incomplete" operandless phis; sealing
//!   `loop` AFTER its own `cond_br` back-edge completes both phis with
//!   the SAME incoming order the manual example's block arguments
//!   produce (`[ 1, %entry ], [ %next_acc, %loop ]`) -- entry-edge
//!   first because `entry`'s `cond_br(is_zero, base, loop)` records the
//!   loop-edge before `loop`'s own `cond_br(done, exit, loop)` records
//!   its self-edge.
//! - The `exit` block's `use_int_var(acc)` resolves through a SINGLE
//!   sealed predecessor (`loop`) straight to `%next_acc` -- no phi at
//!   all, Braun's no-redundant-phi property in action, matching the
//!   manual example's `ret i32 %next_acc`.
//!
//! Run:
//!
//! ```text
//! cargo +1.96.0 run --locked -p factorial_auto_ssa
//! ```

use llvmkit_ir::{
    IntPredicate, IrError, LayoutToken, Linkage, ModuleBrand, SsaBuilder, SsaState, module_new,
};

pub fn build<B: ModuleBrand>(key: &mut LayoutToken<'_, B>) -> Result<(), IrError> {
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = m
        .resolve(
            key.globals()
                .function_builder::<i32, _>("factorial", fn_ty)
                .linkage(Linkage::External)
                .param_name(0, "n")
                .build()?,
        )?
        .with_typed_params::<(i32,)>()?;

    let mut st_b = SsaState::for_function(m, m.resolve(f)?.as_function())?;
    let mut b = SsaBuilder::for_function(key, m.resolve(f)?.as_function(), &mut st_b)?;

    // Same block names, same creation order as the manual example:
    // entry (auto-sealed), base, loop, exit.
    let entry = b.create_block("entry")?;
    let base = b.create_block("base")?;
    let loop_bb = b.create_block("loop")?;
    let exit = b.create_block("exit")?;

    // Variable names ARE the phi result names once the engine inserts
    // them -- declare with exactly the names the manual phis print as.
    let acc_var = b.declare_int_var::<i32, _>("acc");
    let i_var = b.declare_int_var::<i32, _>("i");

    let (n,) = m.resolve(f)?.params();

    // entry: %is_zero = icmp eq i32 %n, 0; def acc=1, i=n (this loop's
    // entry-edge incoming values belong to `entry`, the block they're
    // defined in); br i1 %is_zero, label %base, label %loop.
    b.switch_to_block(entry)?;
    let is_zero = b
        .ins()?
        .int_cmp::<i32, _, _, _>(IntPredicate::Eq, n, 0_i32, "is_zero")?;
    b.def_int_var(acc_var, 1_i32)?;
    b.def_int_var(i_var, n)?;
    b.cond_br(is_zero, base, loop_bb)?;
    // `base` has a single predecessor (entry) and is now fully known.
    b.seal_block(base)?;

    // base: ret i32 1
    b.switch_to_block(base)?;
    b.ret(1_i32)?;

    // loop: read acc/i BEFORE this block's own back-edge is recorded --
    // `loop` is still unsealed (its only known predecessor so far is
    // `entry`), so each read creates an operandless phi named after the
    // variable, head-inserted in creation order (each new phi lands after
    // the block's existing leading phis). Reading `acc` THEN `i` therefore
    // prints `acc` first, matching the manual example's parameter order for
    // `loop` (`acc` before `i`). `next_acc`/
    // `next_i`/`done` reuse the manual example's exact instruction names.
    b.switch_to_block(loop_bb)?;
    let acc = b.use_int_var(acc_var)?;
    let i = b.use_int_var(i_var)?;
    let next_acc = b.ins()?.int_mul(acc, i, "next_acc")?;
    let next_i = b.ins()?.int_sub(i, 1_i32, "next_i")?;
    let done = b
        .ins()?
        .int_cmp::<i32, _, _, _>(IntPredicate::Eq, next_i, 0_i32, "done")?;
    b.def_int_var(acc_var, next_acc)?;
    b.def_int_var(i_var, next_i)?;
    b.cond_br(done, exit, loop_bb)?;
    // `loop`'s predecessor set (entry, loop-self) is now fully known:
    // sealing AFTER the back-edge completes both incomplete phis with
    // the entry-edge first, back-edge second -- matching the manual
    // example's incoming order (the `entry` edge's block arguments, then
    // the `loop` back-edge's).
    b.seal_block(loop_bb)?;

    // exit: `acc`'s single sealed predecessor is `loop`, so this read
    // resolves directly to `%next_acc` with no phi -- ret i32 %next_acc.
    b.switch_to_block(exit)?;
    b.seal_block(exit)?;
    let read = b.use_int_var(acc_var)?;
    b.ret(read)?;

    b.finish()
}

/// The module is minted here rather than in `main` so `?` has a `Result` to
/// return to: `module_new!` is fallible (its brand is a registry key) and
/// `main` reports errors by hand.
fn emit() -> Result<(), IrError> {
    let mut m = module_new!("factorial")?;
    build(&mut m.layout_token())?;
    print!("{m}");
    Ok(())
}

pub fn main() {
    if let Err(e) = emit() {
        eprintln!("error: {e:?}");
        std::process::exit(1);
    }
}
