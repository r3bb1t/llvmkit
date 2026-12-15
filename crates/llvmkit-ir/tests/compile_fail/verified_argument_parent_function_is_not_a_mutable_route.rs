//! llvmkit typestate compile-fail (D1, D8): an argument hands back its parent
//! function at the argument's own capability, so a `ReadOnly` walk cannot hop
//! from an operand that is an argument to that function's blocks and reach a
//! mutator.
//!
//! The walk below is a verified module's: its instructions are `ReadOnly`, and
//! so is the operand one erases to and the `Argument` that operand narrows to.
//! `Argument::parent_function` keeps that capability, so the function's entry
//! block and its instructions are `ReadOnly` too, and the call to
//! `set_fast_math_flags` is refused by `CanMutate`'s own message. While
//! functions carried no capability, `parent_function` handed out a `Mutable`
//! function and this program compiled.
//!
//! The program is never run: the function holds no phi, and only the route
//! has to type-check for the law to be tested.
//!
//! No upstream counterpart: `Argument::getParent` returns a plain
//! `Function *` and LLVM has no verified-module typestate.
use llvmkit_ir::{
    Argument, Dyn, FastMathFlags, InstructionKind, IrBuilder, Linkage, Module, OperandRole, PhiKind,
};

fn main() {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let f = key
        .globals()
        .add_function_dyn(
            "f",
            m.function_type(f32_ty, [f32_ty.as_type()])
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("f");
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let x = m.resolve(f).expect("live ID").param(0).expect("x");
    IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(entry)
        .expect("position")
        .ret(x.as_erased())
        .expect("ret");
    let mut other = Module::dynamic("other").expect("create test module");
    let m = module.verify().expect("verifies");
    for instruction in m
        .resolve(f)
        .expect("live ID")
        .entry_block()
        .expect("coherent function body")
        .expect("a definition")
        .instructions()
        .expect("live block")
    {
        let Some(returned) = instruction
            .classify()
            .operand_occurrence(OperandRole::ReturnValue)
            .expect("live return")
        else {
            continue;
        };
        let Ok(argument) = Argument::try_from(returned.erased_operand()) else {
            continue;
        };
        let parent = argument.parent_function();
        for inner in parent
            .entry_block()
            .expect("coherent function body")
            .expect("a definition")
            .instructions()
            .expect("live block")
        {
            if let Some(InstructionKind::Phi(PhiKind::Fp(phi))) = inner.kind() {
                phi.set_fast_math_flags(&mut other.layout_token(), FastMathFlags::fast())
                    .expect("set");
            }
        }
    }
}
