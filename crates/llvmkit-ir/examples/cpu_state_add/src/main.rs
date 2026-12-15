//! End-to-end `trunc` + `add` demo.
//!
//! Builds the equivalent of:
//!
//! ```llvm
//! ; ModuleID = 'cpu_state_add'
//!
//! define i32 @add(i64 %rax, i64 %rbx, i64 %rcx, i64 %rdx) local_unnamed_addr {
//! entry:
//!   %0 = trunc i64 %rax to i32
//!   %1 = trunc i64 %rbx to i32
//!   %2 = trunc i64 %rcx to i32
//!   %add1 = add i32 %0, %1
//!   %add2 = add i32 %add1, %2
//!   ret i32 %add2
//! }
//!
//! define noundef i32 @main() local_unnamed_addr {
//! entry:
//!   ret i32 1
//! }
//! ```
//!
//! Exercises:
//! - Multi-arg function with named parameters.
//! - `local_unnamed_addr` on both functions.
//! - `noundef` return-attribute on `main`.
//! - `trunc` casts across `i64 -> i32`.
//! - Chained `add` instructions.
//! - Multiple functions in one module.
//!
//! Run:
//!
//! ```text
//! cargo +1.96.0 run --locked -p cpu_state_add
//! ```

use llvmkit_ir::{
    IntValue, IrBuilder, IrError, LayoutToken, Linkage, ModuleBrand, ReturnAttributeFlag,
    UnnamedAddr, module_new,
};

pub fn build<B: ModuleBrand>(key: &mut LayoutToken<'_, B>) -> Result<(), IrError> {
    let m = key.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();

    // ---- `add`: 4 i64 inputs (rax/rbx/rcx/rdx), returns i32. ----
    let add_sig = m.function_type(
        i32_ty,
        [
            i64_ty.as_type(),
            i64_ty.as_type(),
            i64_ty.as_type(),
            i64_ty.as_type(),
        ],
    )?;
    let add_fn = key
        .globals()
        .function_builder::<i32, _>("add", add_sig)
        .linkage(Linkage::External)
        .unnamed_addr(UnnamedAddr::Local)
        .param_name(0, "rax")
        .param_name(1, "rbx")
        .param_name(2, "rcx")
        .param_name(3, "rdx")
        .build()?;

    let entry = m.resolve(add_fn)?.append_basic_block(key, "entry")?;
    let b = IrBuilder::at_end(key, entry)?;

    let rax: IntValue<'_, i64, _> = m.resolve(add_fn)?.param(0)?.try_into()?;
    let rbx: IntValue<'_, i64, _> = m.resolve(add_fn)?.param(1)?.try_into()?;
    let rcx: IntValue<'_, i64, _> = m.resolve(add_fn)?.param(2)?.try_into()?;
    // `rdx` is part of the signature but unused in the body; read it anyway
    // so the example shows all four register params arriving as typed `i64`
    // values.
    let _rdx: IntValue<'_, i64, _> = m.resolve(add_fn)?.param(3)?.try_into()?;

    let t0 = b.trunc(rax, i32_ty, "")?;
    let t1 = b.trunc(rbx, i32_ty, "")?;
    let t2 = b.trunc(rcx, i32_ty, "")?;
    let s1 = b.int_add(t0, t1, "add1")?;
    let s2 = b.int_add(s1, t2, "add2")?;
    b.ret(s2)?;

    // ---- `main`: no params, returns i32, ret-attr `noundef`. ----
    let main_sig = m.function_type(i32_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let main_fn = key
        .globals()
        .function_builder::<i32, _>("main", main_sig)
        .linkage(Linkage::External)
        .unnamed_addr(UnnamedAddr::Local)
        .return_attribute(ReturnAttributeFlag::NO_UNDEF)
        .build()?;
    let entry = m.resolve(main_fn)?.append_basic_block(key, "entry")?;
    let b = IrBuilder::at_end(key, entry)?;
    let one = i32_ty.const_int(1_i32);
    let one_v = IntValue::<i32, _>::try_from(one.as_erased())?;
    b.ret(one_v)?;

    Ok(())
}

/// The module is minted here rather than in `main` so `?` has a `Result` to
/// return to: `module_new!` is fallible (its brand is a registry key) and
/// `main` reports errors by hand.
fn emit() -> Result<(), IrError> {
    let mut m = module_new!("cpu_state_add")?;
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
