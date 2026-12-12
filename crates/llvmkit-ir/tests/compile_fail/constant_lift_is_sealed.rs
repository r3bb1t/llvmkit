//! llvmkit-specific. Array and struct construction in llvm/lib/IR/Constants.cpp
//! assumes admitted element handles. Only llvmkit may attest to the owner
//! and liveness of a value returned from a constant lift.

use llvmkit_ir::{Capability, Constant, DynBrand, IntoConstantValue, IrResult, ModuleRef};

struct External(i32);

impl<'ctx> IntoConstantValue<'ctx, DynBrand> for External {
    fn into_constant<C: Capability>(
        self,
        owner: ModuleRef<'ctx, DynBrand, C>,
    ) -> IrResult<Constant<'ctx, DynBrand, C>> {
        self.0.into_constant(owner)
    }
}

fn main() {}
