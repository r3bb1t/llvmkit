//! Rust 1.96.0 release harness. Compile the candidate with --cfg m5.
use llvmkit_ir::{
    Available, Dyn, DynBrand as B, InstructionView, IntValue, IntValueId, IrBuilder, Module,
    NoFolder, PositionedAtEnd, Type, Value, ValueId,
};
use std::mem::size_of;

fn main() {
    macro_rules! sizes {
        ($($ty:ty),+ $(,)?) => {
            $(println!("{} {}", stringify!($ty), size_of::<$ty>());)+
        };
    }
    sizes!(
        Module<B>,
        Type<'static, B>,
        Value<'static, B>,
        InstructionView<'static, B>,
        IntValue<'static, i32, B>,
        ValueId<B>,
        IntValueId<i32, B>,
        Available<'static, IntValueId<i32, B>>,
        IrBuilder<'static, 'static, B, NoFolder, PositionedAtEnd, Dyn>,
    );
    #[cfg(m5)]
    sizes!(llvmkit_ir::ComputationTarget<B>);
}
