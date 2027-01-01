//! Isolated emission experiment. See the research index.
#![forbid(unsafe_code)]
mod construction;
mod memory;
mod operands;
pub use construction::*;
pub use generativity::{Guard, make_guard};
pub use llvmkit_ir::{
    AddFlags, AtomicLoadOrdering, AtomicRmwOrdering, AtomicStoreOrdering, CmpXchgFailureOrdering,
    CmpXchgSuccessOrdering, FenceOrdering, FloatPredicate, IntPredicate, Len, ScalableLen,
    StaticFloatKind, StaticIntWidth, WiderThan, Width,
};
pub use memory::*;
use operands::Raw;
pub use operands::*;
