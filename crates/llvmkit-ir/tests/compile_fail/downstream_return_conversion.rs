//! llvmkit-specific. Return operands must use the sealed, owner-aware lifts.
use llvmkit_ir::{DynBrand, Value, ir_builder::IntoReturnValue};

struct Local<'ctx>(Value<'ctx, DynBrand>);

impl<'ctx> IntoReturnValue<'ctx, i32, DynBrand> for Local<'ctx> {
    type Operand = Value<'ctx, DynBrand>;
    fn into_return_operand(self) -> Self::Operand {
        self.0
    }
}

fn main() {}
