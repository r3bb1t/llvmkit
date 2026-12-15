//! Builds two functions that exercise the core instruction set:
//!
//! - `atomic_inc`: a release/acquire atomic increment of a 32-bit
//!   counter using `fence` + `atomicrmw add` + `fence`.
//! - `dispatch`: a 3-way `switch` on an opcode argument that selects
//!   `add`/`sub`/`mul` and returns the result. Uses the `Open`/`Closed`
//!   typestate on the `SwitchInst` handle.
//!
//! Target IR:
//!
//! ```llvm
//! ; ModuleID = 'concurrent_counter'
//!
//! define i32 @atomic_inc(ptr %0) {
//! entry:
//!   fence release
//!   %old = atomicrmw add ptr %0, i32 1 monotonic
//!   fence acquire
//!   ret i32 %old
//! }
//!
//! define i32 @dispatch(i32 %0, i32 %1, i32 %2) {
//! entry:
//!   switch i32 %0, label %default [
//!     i32 0, label %do_add
//!     i32 1, label %do_sub
//!     i32 2, label %do_mul
//!   ]
//!
//! do_add:                                           ; preds = %entry
//!   %r_add = add i32 %1, %2
//!   ret i32 %r_add
//!
//! do_sub:                                           ; preds = %entry
//!   %r_sub = sub i32 %1, %2
//!   ret i32 %r_sub
//!
//! do_mul:                                           ; preds = %entry
//!   %r_mul = mul i32 %1, %2
//!   ret i32 %r_mul
//!
//! default:                                          ; preds = %entry
//!   ret i32 0
//! }
//! ```

use llvmkit_ir::{
    AtomicRmwBinOp, AtomicRmwConfig, AtomicRmwOrdering, FenceOrdering, IntValue, IrBuilder,
    IrError, LayoutToken, Linkage, ModuleBrand, Ptr, SyncScope, module_new,
};

pub fn main() -> Result<(), IrError> {
    let mut m = module_new!("concurrent_counter")?;
    let mut key = m.layout_token();
    build_atomic_inc(&mut key)?;
    build_dispatch(&mut key)?;

    let text = format!("{m}");
    print!("{text}");
    Ok(())
}

/// `atomic_inc` --- a fence-bracketed `monotonic` atomic counter
/// increment. The pattern is the canonical fence-based decomposition
/// from <https://llvm.org/docs/Atomics.html>:
///
/// > A Monotonic load followed by an Acquire fence is roughly
/// > equivalent to an Acquire load, and a Monotonic store following a
/// > Release fence is roughly equivalent to a Release store.
///
/// Concretely:
/// 1. `fence release` --- publishes prior writes.
/// 2. `atomicrmw add ptr, i32 1 monotonic` --- atomic increment;
///    returns the old value.
/// 3. `fence acquire` --- ensures subsequent reads observe other
///    threads' releases.
pub fn build_atomic_inc<B: ModuleBrand>(key: &mut LayoutToken<'_, B>) -> Result<(), IrError> {
    let m = key.module();
    let i32_ty = m.i32_type();
    // `add_typed_function::<i32, (Ptr,)>` is the typed primary: the turbofish
    // is the whole schema (returns `i32`, takes one pointer), so there is no
    // separately built `FunctionType`.
    let f = key
        .globals()
        .add_typed_function::<i32, (Ptr,), _>("atomic_inc", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(key, "entry")?;
    let b = IrBuilder::at_end(key, entry)?;

    // fence release
    let _ = b.fence(FenceOrdering::Release, SyncScope::System, "")?;

    // %old = atomicrmw add ptr %counter, i32 1 monotonic
    // `f.params()` hands back the parameter already typed as `PointerValue`
    // — no `f.param(0)?.try_into()?` narrowing step.
    let (counter,) = m.resolve(f)?.params();
    let one = i32_ty.const_int(1_i32);
    let old = b.atomicrmw(
        AtomicRmwBinOp::Add,
        counter,
        one,
        AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System),
        "old",
    )?;

    // fence acquire
    let _ = b.fence(FenceOrdering::Acquire, SyncScope::System, "")?;

    // ret i32 %old
    let result: IntValue<'_, i32, _> = b.resolve(old)?.to_erased().try_into()?;
    b.ret(result)?;
    Ok(())
}

/// `dispatch` --- 3-way `switch` over an opcode value, selecting
/// `add` / `sub` / `mul` over two operands. Demonstrates the
/// `Open` / `Closed` typestate on `SwitchInst`: cases are added
/// through the chainable `add_case` API and the case list is sealed
/// with `finish()`.
pub fn build_dispatch<B: ModuleBrand>(key: &mut LayoutToken<'_, B>) -> Result<(), IrError> {
    let m = key.module();
    let i32_ty = m.i32_type();
    // `add_typed_function::<i32, (i32, i32, i32)>` is the typed primary: the
    // turbofish *is* the signature, so no separate `FunctionType` is built.
    let f = key
        .globals()
        .add_typed_function::<i32, (i32, i32, i32), _>("dispatch", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(key, "entry")?;
    let do_add = m.resolve(f)?.append_basic_block(key, "do_add")?;
    let do_sub = m.resolve(f)?.append_basic_block(key, "do_sub")?;
    let do_mul = m.resolve(f)?.append_basic_block(key, "do_mul")?;
    let default_bb = m.resolve(f)?.append_basic_block(key, "default")?;
    let do_add_label = do_add.id();
    let do_sub_label = do_sub.id();
    let do_mul_label = do_mul.id();
    let default_label = default_bb.id();

    // `f.params()` returns the three arguments already typed as `IntValue<i32>`
    // in declaration order — no per-argument `f.param(n)?.try_into()?` narrowing.
    // Each case body computes a single arithmetic op and returns.
    let (op, a, b_op) = m.resolve(f)?.params();
    {
        let bb = IrBuilder::at_end(key, do_add)?;
        let r = bb.int_add(a, b_op, "r_add")?;
        bb.ret(r)?;
    }
    {
        let bb = IrBuilder::at_end(key, do_sub)?;
        let r = bb.int_sub(a, b_op, "r_sub")?;
        bb.ret(r)?;
    }
    {
        let bb = IrBuilder::at_end(key, do_mul)?;
        let r = bb.int_mul(a, b_op, "r_mul")?;
        bb.ret(r)?;
    }
    {
        let bb = IrBuilder::at_end(key, default_bb)?;
        bb.ret(0_i32)?;
    }

    // Build the entry switch. `add_case` returns the same `Open` handle
    // so the chain reads top-to-bottom; `finish` consumes it to a
    // `Closed` view that no longer accepts new cases at the type level.
    let entry_b = IrBuilder::at_end(key, entry)?;
    let (_sealed, sw) = entry_b.switch_dyn(op, default_label, "")?;
    let _closed = sw
        .add_case(i32_ty.const_int(0_i32), do_add_label)?
        .add_case(i32_ty.const_int(1_i32), do_sub_label)?
        .add_case(i32_ty.const_int(2_i32), do_mul_label)?
        .finish();
    Ok(())
}
