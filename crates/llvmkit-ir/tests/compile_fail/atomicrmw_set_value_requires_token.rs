//! llvmkit typestate compile-fail (Doctrine D1 — no mutation without a token).
//!
//! `AtomicRmwInst::set_value_operand` mutates the IR in place, so — like
//! `Instruction::replace_all_uses_with` — it requires a `&mut LayoutToken`
//! capability witness. Calling it with only the replacement value (no token)
//! must fail to compile. If the token parameter were ever dropped, this
//! fixture would start compiling and trybuild would flag the regression.

use llvmkit_ir::atomicrmw_binop::AtomicRmwBinOp;
use llvmkit_ir::{
    AtomicRmwOrdering, AtomicRmwConfig, IrBuilder, IrResult, Linkage, Module, PointerValue, SyncScope,
};

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("armw-token").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<llvmkit_ir::marker::Dyn>(&mut key).try_position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let twelve = i32_ty.const_int(12_i32);
    let armw = b.atomicrmw(
        AtomicRmwBinOp::Xchg,
        word,
        twelve,
        AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System),
        "armw",
    )?;
    // `atomicrmw` hands back the storable `AtomicRmwInstId`, so one
    // view recovers the opcode handle — this fixture must keep testing the
    // capability token, not id-versus-handle typing.
    let armw = b.resolve(armw)?;

    let replacement = i32_ty.const_int(99_i32);
    // Missing the `&mut LayoutToken` capability token.
    armw.set_value_operand(replacement.as_erased())?;

    b.ret_void()?;
    Ok(())
}
