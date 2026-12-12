#![forbid(unsafe_code)]
//! Procedural macros for llvmkit.
//!
//! `#[derive(IrStruct)]` maps a non-generic named-field Rust struct to an
//! llvmkit named struct schema and generates the matching `<Struct>Value`
//! wrapper. Supported helper attributes are intentionally small:
//! `#[llvmkit(name = "...")]`, `#[llvmkit(packed)]`, and
//! `#[llvmkit(crate = path::to::ir)]`.
//!

use proc_macro::TokenStream;

mod branded;
mod ir_struct;

#[proc_macro_derive(IrStruct, attributes(llvmkit))]
pub fn derive_ir_struct(input: TokenStream) -> TokenStream {
    ir_struct::derive(input)
}

/// Std-trait impls **without the inferred per-parameter bounds** std derive
/// adds — built for the llvmkit family's phantom-branded types.
///
/// `#[derive(Clone)]` on `struct V<'ctx, B: ModuleBrand>` emits
/// `impl<'ctx, B: ModuleBrand + Clone> Clone …`, bounding every type
/// parameter whether or not a field uses it. llvmkit's view types carry
/// their brand and marker parameters only as `PhantomData`, so those bounds
/// are always spurious. This derive emits the same impls with the item's
/// generics copied verbatim and nothing added.
///
/// Without a helper attribute the set is `Clone`, `Copy`, `Debug`,
/// `PartialEq`, `Eq`, `Hash`. `#[branded(…)]` names an explicit subset and
/// may add `Default` (structs only) and the ordering pair `PartialOrd` /
/// `Ord`:
///
/// ```ignore
/// #[derive(Branded)]
/// #[branded(Debug, Clone)]
/// pub struct FunctionCfg<'ctx, B: ModuleBrand + 'ctx> { /* … */ }
///
/// #[derive(Branded)]
/// #[branded(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
/// pub struct BlockId<R: ReturnMarker, B: ModuleBrand> { /* … */ }
/// ```
///
/// `Debug` skips phantom fields (last path segment `PhantomData` or
/// `Invariant`); `PartialEq`, `Hash`, `PartialOrd` and `Ord` are generated
/// from one shared field walk so their contracts cannot drift; a `Copy`
/// request on a type with a non-`Copy` field is still rejected by the
/// compiler (E0204).
///
/// Ordering is opt-in because most branded types are views over arena
/// indices with no meaningful order; where it *is* meaningful — an id that
/// is `(ModuleId, slot)` — a lexicographic order is deterministic across
/// runs, which is what makes a `BTreeMap` keyed by one safe to iterate.
/// Structs order field by field in declaration order; enums order by
/// variant declaration order first, then by payload, matching the std
/// derive's semantics without its bounds (and without an `as` cast on the
/// discriminant). `Ord` demands `Eq` and `PartialOrd` in the same
/// `#[branded(…)]` list, and `PartialOrd` demands `PartialEq` — a missing
/// supertrait is reported at the attribute rather than at the first `a < b`.
#[proc_macro_derive(Branded, attributes(branded))]
pub fn derive_branded(input: TokenStream) -> TokenStream {
    branded::derive(input)
}
