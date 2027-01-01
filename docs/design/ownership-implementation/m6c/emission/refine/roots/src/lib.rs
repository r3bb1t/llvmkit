//! Consumer surface for the no-TLS tests. No duplicate emitter.
#![forbid(unsafe_code)]
pub use refine::root::{Bound, Module, OwnedFunction};
pub use refine::{
    Admission, Declaration, DynBrand, Emitter, Error, Id, Int, IntegerOps, ModuleBrand, Value,
    WidthError, WidthPair,
};

/// Comparison only. The module-scoped caller never imports this.
pub mod explicit {
    pub use refine::Context;
}

#[cfg(feature = "lexical")]
#[doc(hidden)]
pub use refine::root::expansion;

/// Bind a module once for this lexical region. The owner remains a normal value.
#[cfg(feature = "lexical")]
#[macro_export]
macro_rules! bind_module {
    ($name:ident = $owner:expr) => {
        $crate::expansion::make_guard!(identity);
        let mut $name = $crate::expansion::bind($owner, identity);
    };
}
