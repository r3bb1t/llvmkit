//! D13 lab. Scalar binary instructions, two comparisons, one straight-line writer.
#![forbid(unsafe_code)]
mod operator;
#[macro_use]
mod instruction;
mod ir_builder;
mod verifier;
pub use instruction::Opcode;
pub use ir_builder::{Builder, Observation, Operand, scope};
pub use operator::{
    Disjoint, Exact, Family, Fast, Float, Hook, Integer, Property, Scalar, Sign, Type, Wrap,
};
