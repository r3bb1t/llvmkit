//! Narrow consumer contracts over the d16a033b graph. See graph.md.
#![forbid(unsafe_code)]
mod bridge;
pub use bridge::{
    Identity, InstructionId, Occurrence, edges, global_address, global_direct, instruction_id,
};
pub mod arguments;
