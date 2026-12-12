//! Public parser-by-product table mapping slot numbers to IR handles.
//!
//! Direct port of `llvm/include/llvm/AsmParser/SlotMapping.h`. Callers who
//! want to parse a textual snippet *outside* the original module's source
//! pass a [`SlotMapping`] to the parser, which fills in the unnamed-value
//! and named-type tables. Subsequent `parseConstantValue` / `parseType`
//! calls reuse the mapping so unnamed slots stay coherent.
//!
//! The upstream struct is:
//!
//! ```cpp
//! struct SlotMapping {
//!   NumberedValues<GlobalValue *> GlobalValues;
//!   std::map<unsigned, TrackingMDNodeRef> MetadataNodes;
//!   StringMap<Type *> NamedTypes;
//!   std::map<unsigned, Type *> Types;
//! };
//! ```
//!
//! The Rust port keeps all four upstream slots and adds one, with two
//! spelling adjustments:
//!
//! - `GlobalValue *` becomes the typed [`GlobalRef`] enum so callers don't
//!   have to dyn-cast back to a concrete handle (Doctrine D3: erased forms
//!   are explicitly opt-in).
//! - `MetadataNodes` is [`SlotMapping::metadata_nodes`], a
//!   [`NumberedValues<MetadataId<B>>`](NumberedValues) rather than upstream's
//!   `std::map<unsigned, TrackingMDNodeRef>`: llvmkit resolves a metadata
//!   forward reference by reserve-then-fill on a stable [`MetadataId`], so
//!   there is no temporary node for a tracking reference to follow.
//! - [`SlotMapping::attribute_groups`] has no upstream counterpart.
//!   `LLParser::NumberedAttrBuilders` is not published through
//!   `SlotMapping`, because upstream merges every `#N` into its objects in
//!   `validateEndOfModule` and then discards the numbering; llvmkit keeps the
//!   groups (`docs/divergences.md` D9) and therefore has to hand them back so
//!   a follow-on `parse_constant_value_with_slots` / `parse_type_with_slots`
//!   call sees the same table.

use std::collections::BTreeMap;
use std::collections::HashMap;

use llvmkit_macros::Branded;

use llvmkit_ir::{
    Capability, Dyn, FunctionValue, GlobalAlias, GlobalIfunc, GlobalVariable, MetadataId,
    ModuleBrand, Mutable, Type, attributes::AttributeStorage,
};

use crate::numbered_values::NumberedValues;

/// Erased handle for a slot-numbered global. Mirrors the `GlobalValue *`
/// payload of upstream `SlotMapping::GlobalValues`.
///
/// `C` is the capability of the global it holds (D8): the parser's slot table
/// holds the `Mutable` handles of the module it builds.
#[derive(Branded)]
pub enum GlobalRef<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    /// Function definition or declaration. Carries the [`Dyn`] return marker
    /// because the parser cannot pin the static return shape without
    /// depending on the IR-side typed-return surface.
    Function(FunctionValue<'ctx, Dyn, B, C>),
    /// Module-level data — `@x = global ...` / `@x = constant ...`.
    Variable(GlobalVariable<'ctx, B, C>),
    /// Module-level alias — `@x = alias ...`.
    Alias(GlobalAlias<'ctx, B, C>),
    /// Module-level indirect function — `@x = ifunc ...`.
    Ifunc(GlobalIfunc<'ctx, B, C>),
}

impl<'ctx, B: ModuleBrand, C: Capability> From<FunctionValue<'ctx, Dyn, B, C>>
    for GlobalRef<'ctx, B, C>
{
    #[inline]
    fn from(v: FunctionValue<'ctx, Dyn, B, C>) -> Self {
        GlobalRef::Function(v)
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> From<GlobalVariable<'ctx, B, C>>
    for GlobalRef<'ctx, B, C>
{
    #[inline]
    fn from(v: GlobalVariable<'ctx, B, C>) -> Self {
        GlobalRef::Variable(v)
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> From<GlobalAlias<'ctx, B, C>> for GlobalRef<'ctx, B, C> {
    #[inline]
    fn from(v: GlobalAlias<'ctx, B, C>) -> Self {
        GlobalRef::Alias(v)
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> From<GlobalIfunc<'ctx, B, C>> for GlobalRef<'ctx, B, C> {
    #[inline]
    fn from(v: GlobalIfunc<'ctx, B, C>) -> Self {
        GlobalRef::Ifunc(v)
    }
}

/// Slot-numbering tables a textual-IR parser fills in while it walks a
/// module. Public so callers can re-use the tables across follow-on
/// `parse_constant_value_with_slots` / `parse_type_with_slots` calls (mirrors
/// the upstream pass-pointer-and-fill-it pattern in `parseAssemblyString` /
/// `parseConstantValue`).
///
/// The brand separates distinct static modules. Parsers admitting a public
/// mapping also check its types and global identities against their owner
/// because two dynamic modules share a brand.
#[derive(Branded)]
#[branded(Debug)]
pub struct SlotMapping<'ctx, B: ModuleBrand> {
    /// Numbered globals — `@0`, `@1`, ... — keyed by slot id.
    pub global_values: NumberedValues<GlobalRef<'ctx, B>>,
    /// Named struct / opaque-struct types — `%foo` / `%bar`.
    pub named_types: HashMap<String, Type<'ctx, B>>,
    /// Numbered types — `%0`, `%1`, ... — sorted by slot id to match
    /// upstream's `std::map<unsigned, Type *>` ordering.
    pub numbered_types: BTreeMap<u32, Type<'ctx, B>>,
    /// Numbered attribute groups — `#0`, `#1`, ...
    pub attribute_groups: NumberedValues<AttributeStorage>,
    /// Numbered metadata nodes — `!0`, `!1`, ...
    pub metadata_nodes: NumberedValues<MetadataId<B>>,
}

impl<'ctx, B: ModuleBrand> Default for SlotMapping<'ctx, B> {
    #[inline]
    fn default() -> Self {
        Self {
            global_values: NumberedValues::new(),
            named_types: HashMap::new(),
            numbered_types: BTreeMap::new(),
            metadata_nodes: NumberedValues::new(),
            attribute_groups: NumberedValues::new(),
        }
    }
}

impl<'ctx, B: ModuleBrand> SlotMapping<'ctx, B> {
    /// Empty mapping. Equivalent to `SlotMapping{}` in upstream.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use llvmkit_ir::{DynBrand, module_new};

    /// Ports the structural assertions in
    /// `unittests/AsmParser/AsmParserTest.cpp::TEST(AsmParserTest,
    /// SlotMappingTest)` for the surface that doesn't require the parser:
    /// freshly constructed mappings expose empty registries and an
    /// `getNext() == 0` global frontier. The parser-driven part of the
    /// upstream test waits on the parser.
    #[test]
    fn fresh_mapping_is_empty() {
        let m: SlotMapping<'_, DynBrand> = SlotMapping::new();
        assert_eq!(m.global_values.next_unused_id(), 0);
        assert!(m.global_values.is_empty());
        assert!(m.named_types.is_empty());
        assert!(m.numbered_types.is_empty());
        assert!(m.metadata_nodes.is_empty());
    }

    /// llvmkit-specific: a `SlotMapping<'ctx>` borrows handles from a single
    /// module. Closest upstream anchor: the same `SlotMapping` field shape in
    /// `SlotMapping.h` — upstream uses raw pointers so cross-module mixing is
    /// caught only by post-hoc lookups.
    #[test]
    fn slot_mapping_records_typed_globals() {
        let mut module = module_new!("slot_mapping_records_typed_globals").expect("fresh module");
        let mut key = module.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let g = key
            .globals()
            .add_external_global("g", i32_ty.as_type())
            .expect("fresh global");

        let mut mapping: SlotMapping<'_, _> = SlotMapping::new();
        mapping
            .global_values
            .add(0, GlobalRef::Variable(m.resolve(g).expect("live ID")))
            .expect("first slot");

        assert_eq!(mapping.global_values.next_unused_id(), 1);
        match mapping.global_values.get(0) {
            Some(GlobalRef::Variable(stored)) => {
                assert_eq!(*stored, m.resolve(g).expect("live ID"))
            }
            other => panic!("unexpected entry: {other:?}"),
        }
    }
}
