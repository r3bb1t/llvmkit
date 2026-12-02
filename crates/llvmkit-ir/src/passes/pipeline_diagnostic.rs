//! Typed diagnostics for textual pass resolution.

use core::fmt;

/// Declares a closed name table: the enum, its every variant in declaration
/// order (`all()`), each variant's spelling (`$spelling_fn`), and the lookup
/// from a spelling back to its variant (`from_name`, `Name == NAME` as
/// upstream's `PassRegistry.def` rows match), all from one list. A variant
/// cannot exist without appearing in `all()`, so it cannot be left out of
/// name resolution.
macro_rules! name_table {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident => $spelling:expr,
            )+
        }
        $(#[$spelling_meta:meta])*
        pub const fn $spelling_fn:ident(self) -> $spelling_ty:ty;
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $(
                $(#[$variant_meta])*
                $variant,
            )+
        }

        impl $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Every variant, in declaration order.
            pub fn all() -> impl Iterator<Item = Self> {
                Self::ALL.iter().copied()
            }

            $(#[$spelling_meta])*
            pub const fn $spelling_fn(self) -> $spelling_ty {
                match self {
                    $(Self::$variant => $spelling,)+
                }
            }

            /// The variant spelled `name`, if any.
            pub fn from_name(name: &str) -> Option<Self> {
                Self::all().find(|variant| variant.$spelling_fn() == name)
            }
        }
    };
}

/// The pass-manager layer a textual pipeline element is resolved at; it
/// names the layer in upstream's diagnostics ("unknown function pass").
///
/// The variants are not spelled `Module` / `Function`: rustc shortens a type
/// to its bare name in diagnostics only while no other public item shares
/// that name, and a `Module` variant here made every diagnostic about
/// [`crate::Module`] spell it `llvmkit_ir::Module`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PassLayer {
    /// A `ModulePassManager`: passes over the whole module.
    WholeModule,
    /// A `FunctionPassManager`: passes over one function at a time.
    PerFunction,
}

impl fmt::Display for PassLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::WholeModule => "module",
            Self::PerFunction => "function",
        })
    }
}

/// Whether an unknown top-level name was written as a pass or as a pipeline
/// (with an inner pipeline): the word upstream's `parsePassPipeline` uses in
/// "unknown pass name" / "unknown pipeline name".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PipelineEntryKind {
    /// A name with no inner pipeline.
    Pass,
    /// A name with an inner pipeline.
    Pipeline,
}

impl fmt::Display for PipelineEntryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Pass => "pass",
            Self::Pipeline => "pipeline",
        })
    }
}

name_table! {
    /// A pass manager upstream's textual pipeline accepts and llvmkit does
    /// not model: llvmkit has no CGSCC, loop or machine-function layer.
    pub enum UnmodeledPassManager {
        /// `cgscc(...)`: the call-graph SCC pass manager.
        Cgscc => "cgscc",
        /// `coro-cond(...)`: the coroutine-conditional module wrapper.
        CoroCond => "coro-cond",
        /// `loop(...)`: the loop pass manager.
        Loop => "loop",
        /// `loop-mssa(...)`: the loop pass manager with MemorySSA.
        LoopMssa => "loop-mssa",
        /// `machine-function(...)`: the machine-function pass manager.
        MachineFunction => "machine-function",
    }
    /// The name a textual pipeline spells this manager with.
    pub const fn as_str(self) -> &'static str;
}

impl UnmodeledPassManager {
    /// The layer whose pipelines may hold this manager: `cgscc` and
    /// `coro-cond` are module-pipeline elements (`isModulePassName`), the
    /// others function-pipeline elements (`isFunctionPassName`).
    pub const fn layer(self) -> PassLayer {
        match self {
            Self::Cgscc | Self::CoroCond => PassLayer::WholeModule,
            Self::Loop | Self::LoopMssa | Self::MachineFunction => PassLayer::PerFunction,
        }
    }
}

impl fmt::Display for UnmodeledPassManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
