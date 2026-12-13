//! llvmkit typestate compile-fail (D1, D8): a `ReadOnly` value handle cannot
//! be renamed through the `SetName` trait.
//!
//! The walk below is the one an `Inspect` pass receives, a `ModuleView`'s
//! blocks, over a `Module<B, Verified>`, so every instruction it reaches is
//! `ReadOnly`, and so is the value each one erases to and every handle that
//! value narrows to through the handle's own `TryFrom`. `SetName` is
//! implemented for these value handles only where the capability is
//! `CanMutate`, so each trait-qualified call is refused by `CanMutate`'s own
//! message. The token is a second unverified module of the same brand, which
//! type-checks, so nothing but the handle's capability refuses the calls.
//!
//! The handles are `Value`, `Argument`, `Constant`, `StructValue`,
//! `ArrayValue`, `VectorValue`, `IntValue`, `FloatValue`, `ConstantIntValue`
//! and `ConstantFloatValue`, each with a `SetName` impl of its own, and
//! `PointerValue` and `UndefValue`, which stand for the impl the
//! `decl_value_handle!` and `decl_constant_handle!` macros write for every
//! handle they declare.
//!
//! Each impl's bodies call a `set_name` / `clear_name` that carries the same
//! bound, so widening an impl alone breaks the crate's build. This fixture is
//! what fails if an impl is widened and its bodies are routed around those
//! methods, which keep their bound.
//!
//! The program is never run: the module is empty, and only the calls have to
//! type-check for the law to be tested.
//!
//! No upstream counterpart: `Value::setName` is a plain non-const method, and
//! LLVM has no verified-module typestate.
use llvmkit_ir::{
    Argument, ArrLenDyn, ArrayValue, Constant, ConstantFloatValue, ConstantIntValue, DynBrand,
    ElemDyn, FloatDyn, FloatValue, IntDyn, IntValue, LenDyn, Module, PointerValue, ReadOnly,
    SetName, SpaceDyn, StructValue, UndefValue, VectorValue,
};

fn main() {
    // A second unverified module of the same brand: its token type-checks.
    let mut other = Module::dynamic("other").expect("create test module");
    let mut other_key = other.layout_token();
    let m = Module::dynamic("m")
        .expect("create test module")
        .verify()
        .expect("verifies");
    for function in m.functions() {
        for block in function.basic_blocks().expect("coherent function body") {
            for instruction in block.instructions().expect("live block") {
                let value = instruction.to_erased();
                SetName::set_name(value, &mut other_key, "renamed");
                SetName::clear_name(value, &mut other_key);
                if let Ok(argument) = Argument::try_from(value) {
                    SetName::set_name(argument, &mut other_key, "renamed");
                    SetName::clear_name(argument, &mut other_key);
                }
                if let Ok(structure) = StructValue::try_from(value) {
                    SetName::set_name(structure, &mut other_key, "renamed");
                    SetName::clear_name(structure, &mut other_key);
                }
                if let Ok(array) =
                    ArrayValue::<ElemDyn, ArrLenDyn, DynBrand, ReadOnly>::try_from(value)
                {
                    SetName::set_name(array, &mut other_key, "renamed");
                    SetName::clear_name(array, &mut other_key);
                }
                if let Ok(vector) =
                    VectorValue::<ElemDyn, LenDyn, DynBrand, ReadOnly>::try_from(value)
                {
                    SetName::set_name(vector, &mut other_key, "renamed");
                    SetName::clear_name(vector, &mut other_key);
                }
                if let Ok(int) = IntValue::<IntDyn, DynBrand, ReadOnly>::try_from(value) {
                    SetName::set_name(int, &mut other_key, "renamed");
                    SetName::clear_name(int, &mut other_key);
                }
                if let Ok(float) = FloatValue::<FloatDyn, DynBrand, ReadOnly>::try_from(value) {
                    SetName::set_name(float, &mut other_key, "renamed");
                    SetName::clear_name(float, &mut other_key);
                }
                if let Ok(pointer) = PointerValue::<SpaceDyn, DynBrand, ReadOnly>::try_from(value) {
                    SetName::set_name(pointer, &mut other_key, "renamed");
                    SetName::clear_name(pointer, &mut other_key);
                }
                if let Ok(constant) = Constant::try_from(value) {
                    SetName::set_name(constant, &mut other_key, "renamed");
                    SetName::clear_name(constant, &mut other_key);
                    if let Ok(undef) = UndefValue::try_from(constant) {
                        SetName::set_name(undef, &mut other_key, "renamed");
                        SetName::clear_name(undef, &mut other_key);
                    }
                    if let Ok(int) =
                        ConstantIntValue::<IntDyn, DynBrand, ReadOnly>::try_from(constant)
                    {
                        SetName::set_name(int, &mut other_key, "renamed");
                        SetName::clear_name(int, &mut other_key);
                    }
                    if let Ok(float) =
                        ConstantFloatValue::<FloatDyn, DynBrand, ReadOnly>::try_from(constant)
                    {
                        SetName::set_name(float, &mut other_key, "renamed");
                        SetName::clear_name(float, &mut other_key);
                    }
                }
            }
        }
    }
}
