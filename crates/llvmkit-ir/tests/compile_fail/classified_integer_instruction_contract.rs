//! llvmkit-specific contracts for sealed instruction handles.

use llvmkit_ir::{AddInst, BinaryOp, DynBrand, FaddInst, InstructionView, IntegerBinary, SubInst};

fn only_add(_: AddInst<'_, i32, DynBrand>) {}
fn integer_binary<I: IntegerBinary>(_: I) {}

fn invalid(
    add: AddInst<'_, i32, DynBrand>,
    sub: SubInst<'_, i32, DynBrand>,
    view: InstructionView<'_, DynBrand>,
    float: FaddInst<'_, DynBrand>,
    grouped: BinaryOp<'_, DynBrand>,
) {
    only_add(sub);
    only_add(view);
    integer_binary(float);
    let _ = add.is_exact();
    let _ = float.has_no_unsigned_wrap();
    let _ = grouped.is_exact();
}

fn main() {}

// A value view alone cannot grant the crate's trusted PHI minting contract.
struct LocalBrand;
impl llvmkit_ir::ModuleBrand for LocalBrand {}
impl<'ctx> llvmkit_ir::PhiValueId<'ctx, LocalBrand> for llvmkit_ir::GlobalId<LocalBrand> {}
