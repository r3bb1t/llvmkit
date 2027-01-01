//! Isolated emission experiment. See the research index.
#![forbid(unsafe_code)]
mod construction;
mod operands;
pub use construction::*;
pub use generativity::{Guard, make_guard};
pub use llvmkit_ir::{
    AddFlags, FloatPredicate, IntPredicate, Len, ScalableLen, StaticFloatKind, StaticIntWidth,
    WiderThan, Width,
};
use operands::Raw;
pub use operands::*;
