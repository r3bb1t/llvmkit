//! Consumer surface for the no-TLS tests. No duplicate emitter.
#![forbid(unsafe_code)]
pub use refine::root::{Bound, Module};
pub use refine::{
    Admission, Declaration, DynBrand, Emitter, Error, Id, Int, IntegerOps, ModuleBrand, Value,
};

/// Comparison only. The module-scoped caller never imports this.
pub mod explicit {
    pub use refine::Context;
}
