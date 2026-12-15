//! Top-level IR container. Mirrors `llvm/include/llvm/IR/Module.h` and
//! `llvm/lib/IR/Module.cpp`.
//!
//! Top-level container: module identity/name, source filename, data
//! layout, target triple, and module-level asm; the full type-constructor
//! surface required by `IrBuilder` and the `.ll` parser; and functions,
//! globals, aliases, ifuncs, comdats, named metadata, and
//! use-list-order records.
//!
//! ## Identity and verification model
//!
//! A [`Module`] is a linear token that **owns** its `ModuleCore` storage and
//! borrows nothing, so it has no lifetime parameter: it is an ordinary movable
//! value. The token carries a [`ModuleBrand`] and a verification state:
//! [`Unverified`] while IR is still being built and [`Verified`] after
//! structural verification succeeds. Handles store a state-erased
//! [`ModuleRef`] with the same brand, so same-brand APIs reject cross-module
//! values statically and erased/parser paths can still fall back to
//! [`ModuleId`] checks.
//!
//! ## Choosing a brand
//!
//! | Constructor | Brand | Live modules per brand |
//! |---|---|---|
//! | [`Module::branded::<B, _>`](Module::branded) | a type you name | one at a time |
//! | [`Module::branded_once::<B, _>`](Module::branded_once) | a type you name | one, ever |
//! | [`module_new!`](crate::module_new) | fresh, unnameable, per expansion site | one at a time |
//! | [`Module::dynamic`] | [`DynBrand`] | unlimited (registry-exempt) |
//!
//! The first three are kept distinct by a process-global registry; see
//! [`ModuleBrand`]. [`DynBrand`] opts out of the compile-time half of identity
//! and relies on the [`ModuleId`] tag alone.
//!
//! Public handle accessors expose [`ModuleView`], a branded view of the
//! storage. It carries the *type* constructors — interning a type is
//! preservation-neutral, so it needs no mutation authority. Module-structural
//! work — declaring functions, globals, aliases, ifuncs, minting a struct
//! schema's type, and the typestate struct-body setters — requires the
//! unverified [`Module`] token instead.

use crate::Branded;
use crate::CrateOnly;
use core::any::TypeId;
use core::cell::Cell;
use core::hash::{Hash, Hasher};
use core::iter::FusedIterator;
use core::marker::PhantomData;
use core::num::{NonZeroU32, NonZeroU64};
use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use super::addr_space::{AddressSpace, address_space};
use super::array_len::{ArrLen, ArrLenDyn};
use super::attributes::{AttrIndex, AttrKind, AttributeStorage};
use super::basic_block::BasicBlock;
use super::block_params::BlockParamsDyn;
use super::capability::{CanMutate, Capability, ModuleState, Mutable, ReadOnly};
use super::comdat::{ComdatData, ComdatId, ComdatRef, SelectionKind};
use super::constant::{
    Constant, ConstantData, ConstantExprFlags, ConstantExprOpcode, ForwardRefValue,
    IntoConstantValue, IsConstant,
};
use super::constant_range::metadata_constant_int;
use super::constants::ConstantExprOptions;
use super::data_layout::DataLayout;
use super::derived_types::{
    ArrayType, FloatType, FunctionType, IntType, LabelType, MetadataType, PointerType, StructType,
    TargetExtType, TokenType, VectorType, VoidType,
};
use super::element::{ElemDyn, StaticVecElem};
use super::error::{
    BrandError, IrError, IrResult, ModuleIdExhausted, TargetExtParameterRule, TypePosition,
};
use super::float_kind::{Bfloat, Fp128, Half, PpcFp128, X86Fp80};
use super::function::FunctionData;
use super::function::{FunctionBuilder, FunctionValue};
use super::function_signature::TypedVarArgsFunctionValue;
use super::function_signature::{
    FunctionParamList, FunctionReturn, FunctionSignature, SignatureTarget, TypedFunctionValue,
    plan_signature_mint,
};
use super::global_alias::{GlobalAlias, GlobalAliasBuilder, GlobalAliasData};
use super::global_ifunc::{GlobalIfunc, GlobalIfuncBuilder, GlobalIfuncData};
use super::global_value::{DllStorageClass, Linkage, ThreadLocalMode, Visibility};
use super::global_variable::{GlobalBuilder, GlobalVariable, GlobalVariableData};
use super::instruction::InstructionKindData;
use super::int_width::{IntDyn, Width};
use super::intrinsics::IntrinsicFunctionData;
use super::intrinsics::{
    IntrinsicDescriptor, IntrinsicId, IntrinsicNameResolution, descriptor_for_name,
    match_intrinsic_fixed_types, resolve_intrinsic_name,
};
use super::llvm_context::Context;
use super::marker::Dyn;
use super::marker::ReturnMarker;
use super::metadata::{
    MetadataAttachmentSet, MetadataId, MetadataKind, MetadataSlot, MetadataStore,
    SpecializedMetadataNode, StoredBrand,
};
use super::module_flags::{
    ModuleFlagBehavior, ModuleFlagEntry, ModuleFlagKey, module_flag_tuple, resolve_metadata_ref,
};
use super::named_md_node::{
    NamedMetadataId, NamedMetadataName, NamedMetadataNode, NamedMetadataSlot,
};
use super::pass_context::{FunctionView, Globals};
use super::publication_cell::PublicationStorage;
use super::struct_body_state::StructBodyDyn;
use super::struct_body_state::{BodySet, Opaque, StructBodyState};
use super::struct_schema::{FieldLayout, FieldList, MintPlan, StructOf, StructSchema};
use super::r#type::{
    IrType, MAX_INT_BITS, MIN_INT_BITS, StructBody, Type, TypeData, TypeSlot, TypeSlotAccess,
    TypedPointeeSlot,
};
use super::type_components::{lanes, require_component};
use super::typed_pointer_type::TypedPointerType;
use super::unnamed_addr::UnnamedAddr;
use super::value::{
    AdmittedRename, GlobalFieldKind, UseListStorage, Value, ValueData, ValueKindData, ValueSlot,
    ValueSlotAccess,
};
use super::value_id::{
    FunctionId, GlobalAliasId, GlobalId, GlobalIfuncId, TypedFunctionId, TypedVarArgsFunctionId,
    ValueId, ViewIn,
};
use super::value_symbol_table::{PreparedLocalName, ValueSymbolTable};
use super::vec_len::{Len, LenDyn};
use super::verifier::verify_module;
use crate::layout_token::LayoutToken;
use crate::support::alignment::{Align, MaybeAlign};
use crate::support::ap_int::ApInt;

#[cfg(test)]
mod brand_registry_tests;
#[cfg(test)]
mod identity_admission_tests;
#[cfg(test)]
mod signature_publication_tests;

mod identified_types;
pub(crate) mod metadata_edit;
pub(crate) mod named_metadata;
pub use identified_types::TypeWriter;

#[cfg(test)]
mod emission_tests {
    /// llvmkit-specific. InlineAsm::get (llvm/lib/IR/InlineAsm.cpp) uses
    /// FTy->getContext(). An explicit writer must agree with that owner,
    /// even when both contexts assigned the same slot to a function type.
    #[test]
    fn inline_asm_checks_owner_and_revision_before_allocating() -> IrResult<()> {
        let mut module = Module::dynamic("asm")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let foreign = Module::dynamic("other")?;
        let local = ir.function_type_no_parameters(ir.i32_type())?;
        let other = foreign.function_type_no_parameters(foreign.i64_type())?;
        assert_eq!(
            local.slot_trusting_same_module(),
            other.slot_trusting_same_module()
        );
        let caller = layout
            .globals()
            .add_function_dyn("f", local, Linkage::External)?;
        let core = ir.core_ref();
        let before = core.context().value_count();
        let options = crate::InlineAsmOptions::new();
        assert!(matches!(
            layout.inline_asm(other, "", "=r", options),
            Err(IrError::ForeignType)
        ));
        let mut writers = layout.into_function_body(ir.resolve(caller)?)?;
        assert!(matches!(
            writers.operands.inline_asm(other, "", "=r", options),
            Err(IrError::ForeignType)
        ));
        core.edit_revision.set(u64::MAX - 1);
        let asm = writers.operands.inline_asm(local, "", "=r", options)?;
        assert_eq!(asm.function_type().as_type(), local.as_type());
        let mut layout = writers.body.finish(writers.operands)?;
        assert!(matches!(
            layout.inline_asm(local, "nop", "=r", options),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(core.context().value_count(), before + 1);
        core.require_coherent()
    }

    /// llvmkit-specific. LLVM Type.cpp StructType::setBodyOrError and
    /// StructType::setName publish completed declarations, one change each.
    #[test]
    fn named_types_refuse_before_definition_or_rename() -> IrResult<()> {
        let mut module = Module::dynamic("identified")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let named = layout.types().get_or_insert_named_struct("Named")?;
        let completed = layout.types().get_or_insert_named_struct("Complete")?;
        let elements = [ir.i32_type()];
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        layout
            .types()
            .set_struct_body_dyn(completed, elements, false)?;
        let text = ir.to_string();
        let found = layout.types().get_or_insert_named_struct("Named")?;
        assert_eq!(found.as_type(), named.as_type());
        assert!(matches!(
            layout
                .types()
                .set_struct_body_dyn(completed, elements, false),
            Err(IrError::StructBodyAlreadySet { .. })
        ));
        assert!(matches!(
            layout.types().set_struct_body_dyn(named, elements, false),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            layout.types().set_struct_name(named, "Complete"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            layout.types().get_or_insert_named_struct("Fresh"),
            Err(crate::PublicationError::RevisionExhausted)
        ));
        assert!(ir.named_struct("Fresh").is_none());
        assert!(named.is_opaque());
        assert_eq!(ir.to_string(), text);
        core.require_coherent()
    }

    use super::*;

    /// llvmkit-specific interruption of LLParser::validateEndOfModule
    /// while moving a numbered group's alignment into a function. A
    /// previously copied definition survives, but a partial merge cannot
    /// supply a fresh group for use in another declaration.
    #[test]
    fn interrupted_group_resolution_refuses_new_attribute_snapshots() -> IrResult<()> {
        use crate::Attribute;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let mut module = Module::dynamic("groups")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let mut group = AttributeStorage::new();
        group.add(
            AttrIndex::Function,
            Attribute::<DynBrand>::Int(AttrKind::Alignment, 8),
        );
        layout.set_attribute_group(7, group.clone())?;
        let signature = ir.function_type_no_parameters(ir.i32_type())?;
        let id = layout
            .globals()
            .function_builder::<Dyn, _>("f", signature)
            .function_attr_group(7)
            .build()?;
        let function = ir.resolve(id)?;
        let saved = ir.attribute_groups()?;
        assert_eq!(ir.attribute_group(7)?, Some(group.clone()));
        let held = function.data().attributes();
        let result = catch_unwind(AssertUnwindSafe(|| layout.resolve_attribute_groups()));
        drop(held);
        assert!(result.is_err());
        assert_eq!(function.align().align().map(Align::value), Some(8));
        assert_eq!(saved.collect::<Vec<_>>(), [(7, group.clone())]);
        assert!(matches!(
            ir.attribute_group(7),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            ir.attribute_groups(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            layout.set_attribute_group(7, group),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            layout.resolve_attribute_groups(),
            Err(IrError::MutationInterrupted)
        ));
        Ok(())
    }

    /// llvmkit-specific. Module::setSourceFileName and setDataLayout replace
    /// directives while existing observations retain their previous contents.
    #[test]
    fn directive_snapshots_survive_replacement_and_refusal() -> IrResult<()> {
        let mut module = Module::dynamic("directives")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let view = ir.as_view();
        layout.set_source_filename("a.c")?;
        let name = view.source_filename().expect("installed filename");
        let prior = view.data_layout();
        let revision = view.analysis_revision();
        layout.clear_source_filename()?;
        layout.set_data_layout(DataLayout::default())?;
        let current = view.data_layout();
        assert_ne!(view.analysis_revision(), revision);
        assert!(view.source_filename().is_none());
        assert_eq!(&*name, "a.c");
        assert!(!std::sync::Arc::ptr_eq(&prior, &current));
        ir.core_ref().edit_revision.set(u64::MAX);
        let before = ir.to_string();
        assert!(matches!(
            layout.set_module_asm("new"),
            Err(crate::PublicationError::RevisionExhausted),
        ));
        assert!(matches!(
            layout.set_data_layout(DataLayout::default()),
            Err(crate::PublicationError::RevisionExhausted),
        ));
        assert!(std::sync::Arc::ptr_eq(&current, &view.data_layout()));
        assert_eq!(before, ir.to_string());
        ir.core_ref().require_coherent()
    }

    /// llvmkit-specific. LLVM unittests/IR/ModuleTest.cpp setModuleFlag
    /// replaces the operand at a matching key. The tuple, its constant use,
    /// and the named list must share one available revision.
    #[test]
    fn flag_tuple_and_named_operand_publish_together() -> IrResult<()> {
        let mut module = Module::dynamic("flags")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let value = layout.metadata_string("value")?;
        let core = ir.core_ref();
        let behavior = ir.i32_type().const_int(ModuleFlagBehavior::Error.raw());
        let mut other = Module::dynamic("other")?;
        let foreign = other.layout_token().metadata_string("foreign")?;
        let count = ir.metadata_count()?;
        let revision = core.edit_revision.get();
        assert!(matches!(
            layout.set_module_flag(ModuleFlagBehavior::Error, "Key", foreign),
            Err(IrError::ForeignMetadataId)
        ));
        assert_eq!(core.edit_revision.get(), revision);
        assert_eq!(ir.metadata_count()?, count);
        assert!(ir.named_metadata(&NamedMetadataName::ModuleFlags).is_none());
        assert!(!behavior.as_erased().has_uses()?);
        core.edit_revision.set(u64::MAX - 1);
        layout.set_module_flag(ModuleFlagBehavior::Error, "Key", value)?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        assert!(behavior.as_erased().has_one_use()?);
        let before = ir.to_string();
        let count = ir.metadata_count()?;
        assert!(matches!(
            layout.add_module_flag(ModuleFlagBehavior::Error, "Other", value),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(ir.metadata_count()?, count);
        assert_eq!(ir.to_string(), before);
        assert!(behavior.as_erased().has_one_use()?);
        core.require_coherent()
    }

    /// llvmkit-specific publication boundary for LLVM IR/Metadata.cpp
    /// NamedMDNode::addOperand and clearOperands.
    #[test]
    fn named_operands_reserve_before_publication() -> IrResult<()> {
        let mut module = Module::dynamic("named")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let operand = layout.metadata_tuple([])?;
        let id = layout.get_or_insert_named_metadata("list")?;
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        layout.named_metadata_add_operand(id, operand)?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        assert!(matches!(
            layout.named_metadata_clear_operands(id),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(layout.get_or_insert_named_metadata("list")?, id);
        assert!(matches!(
            layout.get_or_insert_named_metadata("missing"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(
            ir.named_metadata(&NamedMetadataName::from("missing"))
                .is_none()
        );
        assert_eq!(ir.named_metadata_get(id).unwrap().operands(), &[operand]);
        core.require_coherent()
    }

    /// llvmkit-specific. Interrupt Module::setModuleFlag between tuple
    /// registration and NamedMDNode::setOperand. Even a lookup through
    /// the get-or-insert writer must now refuse the owner.
    #[test]
    fn interrupted_flag_replacement_blocks_publication() -> IrResult<()> {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let mut module = Module::dynamic("flags")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let value = layout.metadata_string("value")?;
        layout.set_module_flag(ModuleFlagBehavior::Warning, "Key", value)?;
        let behavior = ir.i32_type().const_int(ModuleFlagBehavior::Error.raw());
        let held = ir.core_ref().named_metadata.borrow();
        let result = catch_unwind(AssertUnwindSafe(|| {
            layout.set_module_flag(ModuleFlagBehavior::Error, "Key", value)
        }));
        drop(held);
        assert!(result.is_err());
        assert_eq!(behavior.as_erased().stored_use_count(), 1);
        assert!(matches!(
            behavior.as_erased().has_one_use(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            layout.get_or_insert_named_metadata(NamedMetadataName::ModuleFlags),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            layout.add_module_flag(ModuleFlagBehavior::Warning, "Next", value),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(module.verify(), Err(IrError::MutationInterrupted)));
        Ok(())
    }

    /// llvmkit-specific. LLVM UpgradeModuleFlags replaces each matching
    /// position. All rewritten tuples fit in the last revision, and a
    /// second pass over the upgraded flags needs no further publication.
    #[test]
    fn module_flag_upgrade_publishes_all_positions_together() -> IrResult<()> {
        let mut module = Module::dynamic("upgrade")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let value = layout.metadata_constant(ir.i32_type().const_int(2u32))?;
        for behavior in [ModuleFlagBehavior::Error, ModuleFlagBehavior::Max] {
            layout.add_module_flag(behavior, ModuleFlagKey::PicLevel, value)?;
        }
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        assert!(crate::auto_upgrade::upgrade_module_flags(&mut layout)?);
        assert_eq!(core.edit_revision.get(), u64::MAX);
        let behaviors: Vec<_> = ir.module_flags()?.map(|flag| flag.behavior).collect();
        assert_eq!(behaviors, [ModuleFlagBehavior::Min; 2]);
        assert!(!crate::auto_upgrade::upgrade_module_flags(&mut layout)?);
        core.require_coherent()
    }

    /// llvmkit-specific ownership, index and publication checks before
    /// PHINode::removeIncomingValue and Instruction::setFastMathFlags.
    #[test]
    fn phi_edits_require_live_authority_before_mutation() -> IrResult<()> {
        let mut other = Module::dynamic("other")?;
        let mut module = Module::dynamic("phi")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let next = ir.resolve(f)?.append_basic_block(&mut key, "next")?;
        let pred = entry.id();
        crate::IrBuilder::at_end(&mut key, entry)?.br(next.id())?;
        let builder = crate::IrBuilder::at_end(&mut key, next)?;
        let phi = builder.fp_phi_dyn(ir.f32_type().as_dyn(), "x")?;
        let phi = builder.resolve(phi)?;
        let value = ir.f32_type().const_float(3.0_f32);
        builder.phi_add_incoming_from_value(phi.to_erased(), value, pred)?;
        builder.ret_void()?;
        let flags = crate::FastMathFlags::fast();
        let prior = ir.as_view().analysis_revision();
        assert!(matches!(
            phi.remove_incoming(&mut other.layout_token(), 0),
            Err(IrError::ForeignLayoutToken)
        ));
        assert!(matches!(
            phi.set_fast_math_flags(&mut other.layout_token(), flags),
            Err(IrError::ForeignLayoutToken)
        ));
        assert!(matches!(
            phi.remove_incoming(&mut key, 1),
            Err(IrError::ArgumentIndexOutOfRange { .. })
        ));
        assert!(ir.as_view().matches_analysis_revision(prior));
        phi.set_fast_math_flags(&mut key, flags)?;
        assert!(!ir.as_view().matches_analysis_revision(prior));
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX);
        phi.set_fast_math_flags(&mut key, flags)?;
        assert!(matches!(
            phi.set_fast_math_flags(&mut key, crate::FastMathFlags::empty()),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            phi.remove_incoming(&mut key, 0),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(phi.fast_math_flags(), flags);
        assert_eq!(phi.incoming_count(), 1);
        assert!(value.as_erased().has_uses()?);
        module.verify().map(|_| ())
    }

    /// llvmkit-specific. Refusals before BasicBlock::Create without an
    /// owning function must leave no orphan identity in the arena.
    #[test]
    fn orphan_publication_rejects_bad_names_and_exhaustion() -> IrResult<()> {
        let mut module = Module::dynamic("orphan")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let core = ir.core_ref();
        let before = core.context().value_count();
        assert!(matches!(
            crate::BasicBlock::create_orphan(&mut key, "x\0y"),
            Err(crate::NamedPublicationError::ContainsNul(_))
        ));
        core.edit_revision.set(u64::MAX);
        assert!(matches!(
            crate::BasicBlock::create_orphan(&mut key, "x"),
            Err(crate::NamedPublicationError::Publication(
                crate::PublicationError::RevisionExhausted
            ))
        ));
        assert_eq!(core.context().value_count(), before);
        core.edit_revision.set(1);
        let orphan = crate::BasicBlock::create_orphan(&mut key, "x")?;
        assert!(orphan.parent_function()?.is_none());
        assert_eq!(orphan.name().as_deref(), Some("x"));
        core.require_coherent()
    }

    /// llvmkit-specific. An open SwitchInst::addCase reserves a revision
    /// before writing the case, its value use and its successor use.
    #[test]
    fn switch_case_refusal_preserves_both_reverse_uses() -> IrResult<()> {
        let mut module = Module::dynamic("cases")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let default = ir.resolve(f)?.append_basic_block(&mut key, "default")?;
        let target = ir.resolve(f)?.append_basic_block(&mut key, "case")?;
        let value = ir.i32_type().const_int(7_i32);
        let (_, open) =
            crate::IrBuilder::at_end(&mut key, entry)?.switch(0_i32, default.id(), "")?;
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        let open = open.add_case(1_i32, default.id())?;
        let before = ir.to_string();
        let observed = ir.as_view().analysis_revision();
        assert!(matches!(
            open.add_case(value, target.id()),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(ir.to_string(), before);
        assert!(ir.as_view().matches_analysis_revision(observed));
        assert!(!value.as_erased().has_uses()?);
        assert!(!target.to_erased().has_uses()?);
        core.require_coherent()
    }

    /// llvmkit-specific interruption between SwitchInst::addCase's two
    /// reverse-use insertions. Earlier publications remain independent.
    #[test]
    fn interrupted_switch_case_restricts_only_its_owner() -> IrResult<()> {
        let mut module = Module::dynamic("case-fault")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let target = ir.resolve(f)?.append_basic_block(&mut key, "target")?;
        let (_, open) =
            crate::IrBuilder::at_end(&mut key, entry)?.switch(0_i32, target.id(), "")?;
        let held = target.to_erased().data().use_list.borrow();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            open.add_case(1_i32, target.id())
        }));
        drop(held);
        assert!(result.is_err());
        assert!(matches!(ir.resolve(f), Err(IrError::MutationInterrupted)));
        assert!(matches!(
            ir.verify_borrowed(),
            Err(IrError::MutationInterrupted)
        ));
        Module::dynamic("other")
            .expect("create test module")
            .verify_borrowed()
    }

    /// llvmkit-specific switch preflight. A mismatched final case must
    /// leave earlier block arguments and the switch itself unpublished.
    #[test]
    fn invalid_switch_case_does_not_seed_the_default_phi() -> IrResult<()> {
        let mut module = Module::dynamic("case-type")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let builder = crate::IrBuilder::new_for::<()>(&mut key);
        let (target, _) =
            builder.append_block_with_params(ir.resolve(f)?, &[ir.i32_type().as_type()], "next")?;
        let value = ir.i32_type().const_int(7_i32);
        let args = [value.as_erased()];
        let builder = builder.try_position_at_end(entry)?;
        let before = ir.to_string();
        let revision = ir.as_view().analysis_revision();
        let result = builder.switch_dyn_with_args(
            ir.i32_type().const_zero(),
            (target.id(), &args),
            [(ir.i64_type().const_zero(), target.id(), args.as_slice())],
            "",
        );
        assert!(matches!(result, Err(IrError::TypeMismatch { .. })));
        assert!(!value.as_erased().has_uses()?);
        assert!(ir.as_view().matches_analysis_revision(revision));
        assert_eq!(ir.to_string(), before);
        ir.core_ref().require_coherent()
    }

    /// llvmkit-specific. An invalid InvokeInst::Create call signature or
    /// result name must not seed the normal destination's block arguments.
    #[test]
    fn invoke_admission_precedes_edge_publication() -> IrResult<()> {
        let mut module = Module::dynamic("invoke")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let callee = key
            .globals()
            .add_typed_function::<i32, (), _>("callee", Linkage::External)?;
        let caller = key
            .globals()
            .add_typed_function::<(), (), _>("caller", Linkage::External)?
            .as_function();
        let first = ir.resolve(caller)?.append_basic_block(&mut key, "first")?;
        let second = ir.resolve(caller)?.append_basic_block(&mut key, "second")?;
        let extra = ir.resolve(caller)?.append_basic_block(&mut key, "extra")?;
        let mistyped = ir
            .resolve(caller)?
            .append_basic_block(&mut key, "mistyped")?;
        let unwind = ir.resolve(caller)?.append_basic_block(&mut key, "unwind")?;
        let builder = crate::IrBuilder::new_for::<()>(&mut key);
        let (target, _) = builder.append_block_with_params(
            ir.resolve(caller)?,
            &[ir.i32_type().as_type()],
            "next",
        )?;
        let (unwind_param, _) = builder.append_block_with_params(
            ir.resolve(caller)?,
            &[ir.i64_type().as_type()],
            "unwind_param",
        )?;
        let args = [ir.i32_type().const_int(3).as_erased()];
        let before = ir.to_string();
        let revision = ir.as_view().analysis_revision();
        let invalid = builder.try_position_at_end(first)?.invoke_dyn_with_args(
            ir.resolve(callee)?.as_function(),
            args,
            (target.id(), &args),
            (unwind.id(), &[]),
            "x",
        );
        assert!(matches!(
            invalid,
            Err(IrError::CallArgumentCountMismatch { .. })
        ));
        let invalid = crate::IrBuilder::at_end(&mut key, second)?.invoke_with_args(
            ir.resolve(callee)?,
            (),
            (target.id(), &args),
            (unwind.id(), &[]),
            "bad\0name",
        );
        assert!(matches!(invalid, Err(IrError::InvalidValueName { .. })));
        let invalid = crate::IrBuilder::at_end(&mut key, extra)?.invoke_with_args(
            ir.resolve(callee)?,
            (),
            (target.id(), &args),
            (unwind.id(), &args),
            "x",
        );
        assert!(matches!(invalid, Err(IrError::PhiArgArityMismatch { .. })));
        assert!(!args[0].has_uses()?);
        let invalid = crate::IrBuilder::at_end(&mut key, mistyped)?.invoke_dyn_with_args(
            ir.resolve(callee)?.as_function(),
            args[..0].iter().copied(),
            (target.id(), &args),
            (unwind_param.id(), &args),
            "x",
        );
        assert!(matches!(invalid, Err(IrError::TypeIdentityMismatch { .. })));
        assert_eq!(ir.to_string(), before);
        assert!(ir.as_view().matches_analysis_revision(revision));
        assert!(!args[0].has_uses()?);
        ir.core_ref().require_coherent()
    }

    /// llvmkit-specific. llvm/lib/IR/Instructions.cpp BranchInst and PHINode
    /// are immediately published under one analysis revision.
    #[test]
    fn seeded_edges_share_the_last_revision_after_shape_admission() -> IrResult<()> {
        let mut module = Module::dynamic("case-type")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let bad = ir.resolve(f)?.append_basic_block(&mut key, "bad")?;
        let switch = ir.resolve(f)?.append_basic_block(&mut key, "switch")?;
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let builder = crate::IrBuilder::new_for::<()>(&mut key);
        let (target, _) =
            builder.append_block_with_params(ir.resolve(f)?, &[ir.i32_type().as_type()], "next")?;
        let value = ir.i32_type().const_int(7_i32);
        let args = [value.as_erased()];
        let builder = builder.try_position_at_end(bad)?;
        let before = ir.to_string();
        let revision = ir.as_view().analysis_revision();
        let invalid = builder.cond_br_with_args(true, target.id(), &args, target.id(), &[]);
        assert!(matches!(invalid, Err(IrError::PhiArgArityMismatch { .. })));
        assert!(!args[0].has_uses()?);
        let invalid = crate::IrBuilder::at_end(&mut key, switch)?.switch_dyn_with_args(
            ir.i32_type().const_zero(),
            (target.id(), &args),
            [(ir.i32_type().const_int(4), target.id(), &args[..0])],
            "",
        );
        assert!(matches!(invalid, Err(IrError::PhiArgArityMismatch { .. })));
        assert!(!args[0].has_uses()?);
        assert_eq!(before, ir.to_string());
        assert!(ir.as_view().matches_analysis_revision(revision));
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        crate::IrBuilder::at_end(&mut key, entry)?.cond_br_with_args(
            true,
            target.id(),
            &args,
            target.id(),
            &args,
        )?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        assert!(args[0].has_uses()? && !args[0].has_one_use()?);
        assert!(ir.to_string().contains("br i1 true"));
        core.require_coherent()
    }

    /// llvmkit-specific. Detached CallInst::Create changes use lists,
    /// even before adding its result to a block.
    #[test]
    fn detached_call_requires_publication_and_the_source_owner() -> IrResult<()> {
        let mut other = Module::dynamic("other")?;
        let mut module = Module::dynamic("calls")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i32_type();
        let signature = ir.function_type(ty.as_type(), [ty.as_type()])?;
        let callee = ir.ptr_type_in::<0>().const_null().as_erased();
        let arg = ty.const_int(1_i32);
        let mut make = |name| {
            crate::CallInst::<crate::Dyn, _>::create_detached(
                &mut key,
                signature,
                callee,
                [arg],
                crate::CallSiteConfig::new(name),
            )
        };
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX);
        assert!(matches!(make("x"), Err(IrError::EditRevisionExhausted)));
        assert!(!arg.as_erased().has_uses()?);
        core.edit_revision.set(1);
        assert!(matches!(
            make("bad\0name"),
            Err(IrError::InvalidValueName { .. })
        ));
        assert!(!arg.as_erased().has_uses()?);
        let (instruction, call) = make("x")?;
        assert!(matches!(
            call.with_operand_bundles(&mut other.layout_token(), []),
            Err(IrError::ForeignValueId)
        ));
        assert!(matches!(
            call.set_tail_call_kind(&mut other.layout_token(), crate::TailCallKind::NoTail),
            Err(IrError::ForeignLayoutToken)
        ));
        let before = call.tail_call_kind();
        core.edit_revision.set(u64::MAX);
        assert!(matches!(
            call.set_tail_call_kind(&mut key, crate::TailCallKind::NoTail),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(call.tail_call_kind(), before);
        assert!(matches!(
            call.set_attributes(&mut key, crate::CallAttributeData::default()),
            Err(IrError::EditRevisionExhausted)
        ));
        core.require_coherent()?;
        core.edit_revision.set(2);
        call.set_tail_call_kind(&mut key, crate::TailCallKind::NoTail)?;
        assert_eq!(call.tail_call_kind(), crate::TailCallKind::NoTail);
        instruction.drop_detached(&mut key)?;
        assert!(matches!(
            call.set_attributes(&mut key, crate::CallAttributeData::default()),
            Err(IrError::ErasedValueId)
        ));
        assert!(!arg.as_erased().has_uses()?);
        assert!(matches!(
            call.with_operand_bundles(&mut key, []),
            Err(IrError::ErasedValueId)
        ));
        core.require_coherent()
    }

    /// llvmkit-specific. IRBuilderBase::CreateGlobalString creates the
    /// constant array before the global. A formatting callback must not
    /// publish that array or its byte uses while this owner is observed.
    #[test]
    fn assembly_observation_precedes_global_string_materialization() -> IrResult<()> {
        let mut module = Module::dynamic("observed-global")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let block = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let mut builder = crate::IrBuilder::at_end(&mut key, block)?;
        let byte = ir.i8_type().const_int(b'x').as_erased();
        let owner = ir.core_ref();
        let count = owner.context().value_count();
        let before = ir.as_view().analysis_revision();
        owner
            .with_assembly_observation(|| {
                assert!(matches!(
                    builder.global_string("x", "s", AddressSpace::DEFAULT),
                    Err(IrError::MutationWhilePrinting)
                ));
                Ok(())
            })
            .expect("assembly observation");
        assert!(!byte.has_uses()?);
        assert_eq!(owner.context().value_count(), count);
        assert!(owner.named_value("s").is_none());
        assert_eq!(ir.as_view().analysis_revision(), before);

        builder.global_string("x", "s", AddressSpace::DEFAULT)?;
        assert!(byte.has_one_use()?);
        builder.ret_void()?;
        module.verify().map(|_| ())
    }

    /// llvmkit-specific. IRBuilderBase::CreateGlobalString creates a
    /// constant array with reverse uses before it inserts the global.
    #[test]
    fn global_string_preflight_precedes_constant_uses() -> IrResult<()> {
        let mut module = Module::dynamic("global-strings")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let block = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let mut builder = crate::IrBuilder::at_end(&mut key, block)?;
        let core = ir.core_ref();
        let count = core.context().value_count();
        let observed = ir.as_view().analysis_revision();
        assert!(matches!(
            builder.global_string("test", "f", AddressSpace::DEFAULT),
            Err(IrError::DuplicateGlobalName { .. })
        ));
        assert_eq!(core.context().value_count(), count);
        assert_eq!(ir.as_view().analysis_revision(), observed);
        core.edit_revision.set(u64::MAX);
        assert!(matches!(
            builder.global_string("test", "new", AddressSpace::DEFAULT),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(core.context().value_count(), count);
        assert!(core.named_value("new").is_none());
        core.require_coherent()
    }

    /// llvmkit-specific. Constructor and GlobalVariable::setInitializer
    /// preflight must precede name binding, installation and reverse uses.
    #[test]
    fn global_publication_reserves_before_mutation() -> IrResult<()> {
        let mut module = Module::dynamic("globals")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i32_type();
        let old = ty.const_int(1i32);
        let new = ty.const_int(2i32);
        let wrong = ir.i64_type().const_int(3i64);
        let id = key.globals().add_global("g", old)?;
        let global = ir.resolve(id)?;
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        let count = core.context().value_count();
        assert!(matches!(
            key.globals()
                .global_builder("wrong", ty)
                .initializer(wrong)
                .build(),
            Err(IrError::TypeIdentityMismatch { .. })
        ));
        assert!(matches!(
            key.globals().add_global("bad\0name", new),
            Err(IrError::InvalidValueName { .. })
        ));
        assert!(!wrong.as_erased().has_uses()?);
        assert_eq!(core.edit_revision.get(), u64::MAX - 1);

        let mut edit = key.globals().edit_global(id)?;
        edit.set_linkage(Linkage::Internal)?;
        assert!(matches!(
            edit.set_initializer(wrong),
            Err(IrError::TypeIdentityMismatch { .. })
        ));
        edit.set_initializer(new)?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        let observed = ir.as_view().analysis_revision();
        assert!(matches!(
            edit.clear_initializer(),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            edit.set_section("later"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(!global.has_section());
        assert_eq!(global.linkage(), Linkage::Internal);
        assert!(global.has_initializer()?);
        assert!(!old.as_erased().has_uses()?);
        assert_eq!(new.as_erased().num_uses()?, 1);
        assert!(matches!(
            key.globals().add_global("refused", 4i32),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            key.globals().alias_builder("refused", ty, global).build(),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            key.globals().ifunc_builder("refused", ty, global).build(),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(core.named_value("refused").is_none());
        assert!(core.named_value("wrong").is_none());
        assert!(!global.as_erased().has_uses()?);
        assert_eq!(new.as_erased().num_uses()?, 1);
        assert_eq!(core.context().value_count(), count);
        assert_eq!(ir.as_view().analysis_revision(), observed);
        ir.verify_borrowed()
    }

    /// llvmkit-specific. Unwind in Use::set after removing the old use
    /// but before installing the new one. The second write on this editor
    /// shares a revision and still needs its own interruption guard.
    /// An interrupted GlobalVariable::setInitializer
    /// (llvm/lib/IR/Globals.cpp) cannot supply a fresh initializer through
    /// the retained global or a previously acquired Module::globals range.
    #[test]
    fn interrupted_global_initializer_blocks_further_publication() -> IrResult<()> {
        use crate::value::ValueSlotAccess;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let mut module = Module::dynamic("global-unwind")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i32_type();
        let old = ty.const_int(1i32);
        let new = ty.const_int(2i32);
        let id = key.globals().add_global("g", old)?;
        let retained = ir.resolve(id)?;
        let mut snapshot = ir.as_view().globals()?;
        assert_eq!(retained.initializer()?, Some(old.as_constant()));
        let mut edit = key.globals().edit_global(id)?;
        edit.set_section("first")?;
        let slot = new.as_erased().slot_trusting_same_module();
        let held = ir.core_ref().context().use_list_of(slot).borrow();
        let result = catch_unwind(AssertUnwindSafe(|| edit.set_initializer(new)));
        drop(held);
        assert!(result.is_err());
        assert_eq!(old.as_erased().stored_use_count(), 0);
        assert!(matches!(
            old.as_erased().has_uses(),
            Err(IrError::MutationInterrupted)
        ));
        let previous = snapshot.next().expect("global present before interruption");
        drop(snapshot);
        assert!(matches!(
            retained.initializer(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            previous.initializer(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            retained.has_initializer(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            previous.has_initializer(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            retained.has_definitive_initializer(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            edit.clear_section(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            key.globals().add_global("another", old),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(module.verify(), Err(IrError::MutationInterrupted)));
        Ok(())
    }

    /// llvmkit-specific. SSAUpdater::GetValueAtEndOfBlock can retire a PHI
    /// while sealing. Revision refusal must preserve its pending operands
    /// and the cursor so that the caller can retry.
    #[test]
    fn ssa_seal_and_terminator_reserve_before_writing() -> IrResult<()> {
        let mut module = Module::dynamic("seal")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let id = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let f = ir.resolve(id)?;
        let mut state = crate::SsaState::for_function(ir, f)?;
        let mut builder = crate::SsaBuilder::for_function(&mut key, f, &mut state)?;
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        let x = builder.declare_int_var::<i32, _>("x");
        let entry = builder.create_block("entry")?;
        let next = builder.create_block("next")?;
        builder.switch_to_block(entry)?;
        builder.def_int_var(x, 1_i32)?;
        builder.br(next)?;
        builder.switch_to_block(next)?;
        let phi = builder.use_int_var(x)?.id();
        assert_eq!(core.edit_revision.get(), u64::MAX);
        let revision = ir.as_view().analysis_revision();
        let before = ir.to_string();
        assert!(matches!(
            builder.seal_block(next),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            builder.ret_void(),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(builder.current_block()?.id(), next.id());
        assert_eq!(ir.to_string(), before);
        assert!(ir.try_view(phi).is_some());
        assert!(ir.as_view().matches_analysis_revision(revision));
        core.edit_revision.set(1);
        builder.seal_block(next)?;
        assert!(ir.try_view(phi).is_none());
        builder.ret_void()?;
        builder.finish()?;
        module.verify().map(|_| ())
    }

    /// llvmkit-specific. LLVM SSAUpdater::Initialize has no owned
    /// declaration scope to exhaust.
    #[test]
    fn exhausted_ssa_identity_rejects_reuse() -> IrResult<()> {
        let mut module = Module::dynamic("scope")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let id = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let f = ir.resolve(id)?;
        ir.core_ref().next_ssa_builder_id.set(u64::MAX - 1);
        let mut state = crate::SsaState::for_function(ir, f)?;
        assert!(matches!(
            crate::SsaState::for_function(ir, f),
            Err(IrError::SsaIdentityExhausted)
        ));
        assert!(matches!(
            crate::SsaBuilder::for_function(&mut key, f, &mut state),
            Err(IrError::SsaIdentityExhausted)
        ));
        assert!(f.entry_block()?.is_none());
        ir.core_ref().require_coherent()
    }

    /// llvmkit-specific reservation around BasicBlock::splitBasicBlock
    /// and CloneBasicBlock (llvm/lib/Transforms/Utils/CloneFunction.cpp).
    /// Both operations belong to one editor. A subsequent observation
    /// prevents the next clone from reusing its last revision.
    #[test]
    fn region_clone_shares_the_reshape_revision_until_observation() -> IrResult<()> {
        let mut module = Module::dynamic("clone")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let id = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let f = ir.resolve(id)?;
        let entry = f.append_basic_block(&mut key, "entry")?;
        let exit = f.append_basic_block(&mut key, "exit")?;
        let start = entry.id().as_dyn();
        let end = exit.id().as_dyn();
        let (_, branch) = crate::IrBuilder::at_end(&mut key, entry)?.br(exit.id())?;
        crate::IrBuilder::at_end(&mut key, exit)?.ret_void()?;
        let cond =
            crate::IntValue::<bool, _, _>::try_from(ir.bool_type().const_int(true).as_erased())?
                .id();
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        let mut editor = crate::pass_context::FnReshape::<_, ()>::new(key, f.as_view(), ());
        let dispatch = editor.split_block(start, &branch.as_view(), "dispatch")?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        let cloned = editor.clone_computation_region(&[end], dispatch, cond, ".copy")?;
        let copy = cloned.block(end).expect("exit was cloned");
        let edges = editor.pending_cfg_updates().collect::<Vec<_>>();
        assert_eq!(edges.len(), 4);
        let observed = ir.as_view().analysis_revision();
        let body = ir.to_string();
        assert!(matches!(
            editor.clone_computation_region(&[dispatch, end, copy], start, cond, ".again"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(ir.to_string(), body);
        assert!(editor.pending_cfg_updates().eq(edges));
        assert!(ir.as_view().matches_analysis_revision(observed));
        module.verify().map(|_| ())
    }

    enum InterruptedCfg {
        Clone,
        Plan,
    }

    fn interrupt_exit_phi(operation: InterruptedCfg) -> IrResult<()> {
        use crate::{CfgBlockPlacement, CfgEdgeTarget, CfgEditPlan, CfgTerminator, IrBuilder};
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let mut module = Module::dynamic("interrupted-exit")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let id = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let f = ir.resolve(id)?;
        let entry = f.append_basic_block(&mut key, "entry")?;
        let body = f.append_basic_block(&mut key, "body")?;
        let start = entry.id().as_dyn();
        let source = body.id().as_dyn();
        let (_, branch) = IrBuilder::at_end(&mut key, entry)?.br(body.id())?;
        let builder = IrBuilder::new_for::<()>(&mut key);
        let (exit, _) = builder.append_block_with_params(f, &[ir.i32_type().as_type()], "exit")?;
        let target = exit.id().as_dyn();
        let value = ir.i32_type().const_int(7_i32).as_erased();
        let (_, term) = builder.try_position_at_end(body)?.cond_br_with_args(
            true,
            exit.id(),
            &[value],
            exit.id(),
            &[value],
        )?;
        IrBuilder::at_end(&mut key, exit)?.ret_void()?;
        ir.verify_borrowed()?;

        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        let mut editor = crate::pass_context::FnReshape::<_, ()>::new(key, f.as_view(), ());
        let dispatch = editor.split_block(start, &branch.as_view(), "dispatch")?;
        let committed: Vec<_> = editor.pending_cfg_updates().collect();
        assert_eq!(committed.len(), 3);
        assert_eq!(value.num_uses()?, 2);

        // Fault after installing a terminator, at addition or removal of a
        // reverse PHI use. The previous split shares this analysis revision.
        let held = value.data().use_list.borrow();
        let fault = catch_unwind(AssertUnwindSafe(|| -> IrResult<()> {
            match operation {
                InterruptedCfg::Clone => {
                    let condition = crate::IntValue::<bool, _, _>::try_from(
                        ir.bool_type().const_int(true).as_erased(),
                    )?;
                    editor.clone_computation_region(&[source], dispatch, condition.id(), ".new")?;
                }
                InterruptedCfg::Plan => {
                    let mut plan = CfgEditPlan::new()?;
                    let forward = plan.reserve_block(CfgBlockPlacement::End, "forward");
                    plan.replace_terminator(
                        term.as_view().replaceable_terminator().unwrap(),
                        CfgTerminator::Branch(CfgEdgeTarget::Planned(forward.id())),
                    );
                    plan.terminate_block(
                        forward,
                        CfgTerminator::Branch(CfgEdgeTarget::Existing {
                            block: target,
                            incoming: vec![value.id()],
                        }),
                    )?;
                    editor.apply_cfg_edit(plan)?;
                }
            }
            Ok(())
        }));
        drop(held);
        assert!(fault.is_err());
        assert_eq!(core.edit_revision.get(), u64::MAX);
        assert!(matches!(
            editor.edit_br(dispatch),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            ir.verify_borrowed(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(editor.pending_cfg_updates().eq(committed));
        Ok(())
    }

    /// llvmkit-specific interruption of CloneBasicBlock's exit PHI repair.
    /// The driver must see only completed edits in its cfg::Update list.
    #[test]
    fn interrupted_region_clone_keeps_the_committed_cfg_log() -> IrResult<()> {
        interrupt_exit_phi(InterruptedCfg::Clone)
    }

    /// llvmkit-specific interruption while applying a plan that coalesces
    /// parallel predecessors. See PHINode::removeIncomingValue.
    #[test]
    fn interrupted_cfg_plan_keeps_the_committed_cfg_log() -> IrResult<()> {
        interrupt_exit_phi(InterruptedCfg::Plan)
    }

    /// llvmkit-specific interruption in Value::replaceAllUsesWith during
    /// trivial PHI removal. Reusing the revision must arm a fresh guard.
    #[test]
    fn interrupted_ssa_seal_refuses_resume_and_finish() -> IrResult<()> {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let mut module = Module::dynamic("interrupted-seal")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let id = key
            .globals()
            .add_typed_function::<i32, (), _>("f", Linkage::External)?
            .as_function();
        let f = ir.resolve(id)?;
        let mut state = crate::SsaState::for_function(ir, f)?;
        let mut builder = crate::SsaBuilder::for_function(&mut key, f, &mut state)?;
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        let x = builder.declare_int_var::<i32, _>("x");
        let entry = builder.create_block("entry")?;
        let next = builder.create_block("next")?;
        builder.switch_to_block(entry)?;
        let value = ir.i32_type().const_int(7_i32);
        builder.def_int_var(x, value)?;
        builder.br(next)?;
        builder.switch_to_block(next)?;
        let phi = builder.use_int_var(x)?;
        builder.ret(phi)?;
        assert_eq!(phi.as_erased().num_uses()?, 1);
        let held = value.as_erased().data().use_list.borrow();
        let fault = catch_unwind(AssertUnwindSafe(|| builder.seal_block(next)));
        drop(held);
        assert!(fault.is_err());
        // RAUW already drained the old list before registering the new use.
        assert_eq!(phi.as_erased().stored_use_count(), 0);
        assert_eq!(core.edit_revision.get(), u64::MAX);
        assert!(matches!(
            builder.seal_block(next),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            builder.finish(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            crate::SsaBuilder::for_function(&mut key, f, &mut state),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            ir.verify_borrowed(),
            Err(IrError::MutationInterrupted)
        ));
        Ok(())
    }

    /// llvmkit-specific reservation before SplitCriticalEdge and
    /// BranchInst::setSuccessor. The log describes only committed edges.
    #[test]
    fn cfg_refusal_preserves_edge_log_and_typed_handle() -> IrResult<()> {
        let mut module = Module::dynamic("reshape")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let id = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let f = ir.resolve(id)?;
        let mut state = crate::SsaState::for_function(ir, f)?;
        let mut builder = crate::SsaBuilder::for_function(&mut key, f, &mut state)?;
        let entry = builder.create_block("entry")?;
        let left = builder.create_block("left")?;
        let right = builder.create_block("right")?;
        builder.switch_to_block(entry)?;
        builder.cond_br(true, left, right)?;
        builder.switch_to_block(left)?;
        builder.br(right)?;
        builder.switch_to_block(right)?;
        builder.ret_void()?;
        builder.finish()?;

        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX);
        let mut editor = crate::pass_context::FnReshape::<_, ()>::new(key, f.as_view(), ());
        let before = ir.to_string();
        let entry = entry.id().as_dyn();
        let left = left.id().as_dyn();
        let mut edge = editor.edit_br(left)?;
        assert!(matches!(
            edge.split("new"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            edge.redirect(left, &[]),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            editor.edit_cond_br(entry)?.remove_then(),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(editor.pending_cfg_updates().len(), 0);
        assert!(!editor.is_dirty());
        assert_eq!(ir.to_string(), before);
        core.edit_revision.set(1);
        editor.edit_cond_br(entry)?.remove_else()?;
        let after = ir.to_string();
        let committed = editor.pending_cfg_updates().len();
        assert!(committed > 0);
        // The collapse consumed the old handle. Narrowing again observes
        // the surviving unconditional branch.
        assert!(matches!(
            editor.edit_cond_br(entry),
            Err(IrError::CfgEdit(
                crate::CfgEditError::TerminatorKindMismatch { .. }
            ))
        ));
        assert_eq!(editor.pending_cfg_updates().len(), committed);
        assert_eq!(ir.to_string(), after);
        module.verify().map(|_| ())
    }

    /// llvmkit-specific reservation checks for IRBuilderBase::CreateBr
    /// and BasicBlock::splitBasicBlock. A split must reserve before splicing.
    #[test]
    fn branch_and_split_reserve_before_linking() -> IrResult<()> {
        let mut module = Module::dynamic("edges")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let view = ir.resolve(f)?;
        let entry = view.append_basic_block(&mut key, "entry")?;
        let target = view.append_basic_block(&mut key, "target")?;
        let dest = target.id();
        let (target, ret) = crate::IrBuilder::at_end(&mut key, target)?.ret_void()?;
        let original = ir.to_string();
        let branch = crate::IrBuilder::at_end(&mut key, entry)?;
        ir.core_ref().edit_revision.set(u64::MAX);
        assert!(matches!(
            branch.br(dest),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(original, ir.to_string());
        assert!(matches!(
            target.split_at(&mut key, &ret.as_view(), "refused"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(original, ir.to_string());
        ir.core_ref().require_coherent()
    }

    /// llvmkit-specific accounting around IRBuilderBase::CreateInsertValue.
    /// The second named insertion can fail after a successful first one.
    #[test]
    fn schema_build_preserves_partial_success_on_exhaustion() -> IrResult<()> {
        #[derive(crate::IrStruct)]
        #[llvmkit(crate = crate)]
        struct Pair {
            x: i32,
            y: i32,
        }
        let pair = Pair { x: 1, y: 2 };
        let mut module = crate::module_new!("fields")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let schema = key.types().get_or_insert_struct_of::<Pair>()?;
        let builder =
            crate::IrBuilder::with_folder(&mut key, crate::NoFolder).position_at_end(entry)?;
        ir.core_ref().edit_revision.set(u64::MAX - 1);
        assert!(matches!(
            schema.build(&builder, pair.x, pair.y, "p"),
            Err(crate::FieldEmissionError::Publication(
                crate::NamedPublicationError::Publication(
                    crate::PublicationError::RevisionExhausted
                )
            ))
        ));
        let body = ir.to_string();
        assert!(body.contains("%p.x = insertvalue"));
        assert!(!body.contains("%p.y = insertvalue"));
        assert_eq!(builder.into_insert_block().instructions()?.count(), 1);
        ir.core_ref().require_coherent()
    }

    /// llvmkit-specific first-write accounting around IRBuilderBase::Insert.
    /// No counter is available for a second invalidation in this scope.
    #[test]
    fn protected_publications_share_only_unobserved_invalidation() -> IrResult<()> {
        let mut module = Module::dynamic("last-revision")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
        let view = ir.resolve(f)?;
        let (param,) = view.params();
        let entry = view.append_basic_block(&mut key, "entry")?;
        let mut builder = crate::IrBuilder::at_end(&mut key, entry)?;
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        let result = builder.with_position(|position| {
            let input = position.available_value(param.id())?;
            let _folded =
                position.int_add_with_flags(1i32, 2i32, crate::AddFlags::new(), "folded")?;
            assert_eq!(core.edit_revision.get(), u64::MAX - 1);
            let first =
                position.int_add_with_flags(input, 1i32, crate::AddFlags::new(), "first")?;
            let second =
                position.int_add_with_flags(first, 1i32, crate::AddFlags::new(), "second")?;
            assert_eq!(core.edit_revision.get(), u64::MAX);
            // A cache key sampled after either write must remain distinct
            // from the key after any subsequent successful publication.
            let observed = ir.as_view().analysis_revision();
            assert!(matches!(
                position.int_add_with_flags(second, 1i32, crate::AddFlags::new(), "refused"),
                Err(IrError::EditRevisionExhausted)
            ));
            assert!(observed == ir.as_view().analysis_revision());
            assert!(position.try_view(second.id()).is_some());
            position.int_add_with_flags(1i32, 2i32, crate::AddFlags::new(), "folded-again")?;
            let literal = position.literal(crate::FieldLiteral::<i32>::from_layout(999))?;
            assert_eq!(position.resolve(literal.id())?.as_erased().num_uses()?, 0);
            assert!(observed == ir.as_view().analysis_revision());
            Ok(second.id())
        })?;
        assert!(matches!(
            builder.with_position(|position| position
                .int_add_with_flags(result, 1i32, crate::AddFlags::new(), "another-scope")
                .map(|_| ())),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(builder.into_insert_block().instructions()?.count(), 2);
        core.require_coherent()
    }

    /// llvmkit-specific ownership and revision preflight for
    /// Module::getOrInsertComdat and Comdat::setSelectionKind. A definition
    /// publishes the selection kind and both table entries together.
    #[test]
    fn comdat_definition_and_selection_share_one_publication() -> IrResult<()> {
        let mut module = Module::dynamic("comdat")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let mut other = Module::dynamic("other")?;
        let mut foreign = other.layout_token();
        let own = key.globals().get_or_insert_comdat("same")?;
        let outside = foreign.globals().get_or_insert_comdat("same")?;
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        assert!(matches!(
            key.globals()
                .set_comdat_selection_kind(outside, SelectionKind::Largest),
            Err(IrError::ForeignComdat)
        ));
        assert_eq!(own.selection_kind(), SelectionKind::Any);
        assert_eq!(outside.selection_kind(), SelectionKind::Any);
        let last = key
            .globals()
            .define_comdat("last", SelectionKind::Largest)?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        assert_eq!(ir.comdat("last"), Some(last));
        assert_eq!(key.globals().get_or_insert_comdat("last")?, last);
        key.globals()
            .set_comdat_selection_kind(last, SelectionKind::Largest)?;
        assert!(matches!(
            key.globals()
                .set_comdat_selection_kind(last, SelectionKind::SameSize),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(last.selection_kind(), SelectionKind::Largest);
        assert!(matches!(
            key.globals().get_or_insert_comdat("refused"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(ir.comdat("refused").is_none());
        assert_eq!(ir.as_view().comdats()?.len(), 2);
        core.require_coherent()
    }

    /// llvmkit-specific first-write accounting for Function::setPrefixData.
    /// The last available revision is shared until a read observes it.
    #[test]
    fn function_writes_preflight_their_revision_and_operands() -> IrResult<()> {
        let mut module = Module::dynamic("function-publication")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let id = key.globals().add_function_dyn(
            "f",
            ir.function_type_no_parameters(ir.i32_type())?,
            Linkage::External,
        )?;
        let local = ir.i32_type().const_int(4i32);
        let other = Module::dynamic("other")?;
        let foreign = other.i32_type().const_int(9i32);
        let mut edit = key.globals().edit_function(id)?;
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        assert!(matches!(
            edit.set_prefix_data(foreign),
            Err(IrError::ForeignValueId)
        ));
        assert_eq!(core.edit_revision.get(), u64::MAX - 1);
        edit.set_prefix_data(local)?;
        edit.set_section("text")?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        let observed = ir.as_view().analysis_revision();
        assert!(matches!(
            edit.clear_prefix_data(),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            edit.clear_section(),
            Err(IrError::EditRevisionExhausted)
        ));
        edit.set_section("text")?;
        assert_eq!(ir.resolve(id)?.section().as_deref(), Some("text"));
        assert!(local.as_erased().has_one_use()?);
        assert!(!foreign.as_erased().has_uses()?);
        assert_eq!(ir.as_view().analysis_revision(), observed);
        Ok(())
    }

    /// llvmkit-specific. LLVM Instruction::setNonNeg and
    /// dropPoisonGeneratingFlags change a cast in place. Restoring the bit
    /// cannot revive a target even if all writes share an analysis revision.
    #[test]
    fn flag_changes_expire_matches_on_a_shared_revision() -> IrResult<()> {
        use crate::{InstructionCloneError, IrBuilder};
        let mut module = Module::dynamic("cast-revision")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i8,), _>("f", Linkage::External)?;
        let view = ir.resolve(f)?;
        let (param,) = view.params();
        let entry = view.append_basic_block(&mut key, "entry")?;
        let builder = IrBuilder::at_end(&mut key, entry)?;
        let masked = builder.int_and(param, 127i8, "masked")?;
        let wide = builder.zext(masked, ir.i32_type(), "wide")?;
        builder.ret(wide)?;

        let mut instructions = view.as_function().entry_block()?.unwrap().instructions()?;
        let masked = instructions.next().unwrap().as_computation().unwrap();
        let wide = instructions.next().unwrap();
        let core = ir.core_ref();
        let slot = wide.slot_trusting_same_module();
        let ValueKindData::Instruction(data) = &core.context().value_data(slot).kind else {
            unreachable!("the cast has an instruction payload");
        };
        let writer = Cell::new(0);
        core.edit_revision.set(u64::MAX - 1);
        let change = |non_negative| -> IrResult<()> {
            let edit = core.begin_publication(Some(&writer))?;
            data.set_zext_non_negative(&edit, non_negative);
            edit.complete();
            Ok(())
        };
        change(true)?;
        let direct = masked.edit_target()?;
        let cast = wide.as_computation().unwrap();
        let before = direct.clone().depending_on(cast.edit_target()?);
        change(false)?;
        let changed = cast.edit_target()?;
        change(true)?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        for stale in [&before, &changed] {
            assert!(matches!(
                stale.admit(ir.capability_ref()),
                Err(IrError::InstructionClone(
                    InstructionCloneError::StaleTarget
                ))
            ));
        }
        direct.admit(ir.capability_ref())?;
        cast.edit_target()?.admit(ir.capability_ref())?;
        ir.verify_borrowed()
    }

    /// llvmkit-specific analysis dependency for Instruction::clone
    /// (llvm/lib/IR/Instruction.cpp). A read after a write fences that
    /// revision. Refusing the old premise must leave the writer usable.
    #[test]
    fn target_analysis_fences_a_live_patch_once() -> IrResult<()> {
        use crate::{FnPatch, InstructionCloneError, IrBuilder, VerifiedRead};
        let mut module = Module::dynamic("patch-revision")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
        let view = ir.resolve(f)?;
        let (param,) = view.params();
        let entry = view.append_basic_block(&mut key, "entry")?;
        let builder = IrBuilder::at_end(&mut key, entry)?;
        let sum = builder.int_add(param, 1i32, "sum")?;
        let result = builder.int_add(sum, 1i32, "result")?;
        builder.ret(result)?;

        let function = ir.as_view().functions()?.next().unwrap();
        ir.core_ref().edit_revision.set(u64::MAX - 2);
        let mut editor = FnPatch::<_, ()>::new(key, function, ());
        let mut instructions = function.entry_block()?.unwrap().instructions()?;
        let sum = instructions.next().unwrap().as_computation().unwrap();
        let ret = instructions.last().unwrap().placed().unwrap();
        assert!(!editor.is_dirty());
        editor.clone_computation_before(sum, ret, "first")?;
        let direct = sum.edit_target()?;
        let read = VerifiedRead::for_pass(editor.module())?;
        let dependent = direct.clone().with_analysis(read)?;
        editor.clone_target_before(&dependent, ret, "second")?;
        // A dirty query must leave this last revision available for further writes.
        assert!(editor.is_dirty());
        assert_eq!(ir.core_ref().edit_revision.get(), u64::MAX);
        assert!(matches!(
            editor.clone_target_before(&dependent, ret, "stale"),
            Err(IrError::InstructionClone(
                InstructionCloneError::StaleTarget
            ))
        ));
        // Attaching the old verified read late must not silently capture
        // the newer revision. A refusal must leave the revision shareable.
        assert!(matches!(
            direct.clone().with_analysis(read),
            Err(IrError::InstructionClone(
                InstructionCloneError::StaleTarget
            ))
        ));
        editor.clone_target_before(&direct, ret, "independent")?;
        ir.verify_borrowed()
    }

    /// llvmkit-specific exhaustion test for IRBuilderBase::Insert. An
    /// unsuccessful admission must not register uses, link or reserve a name.
    #[test]
    fn memory_publication_checks_revision_before_writing() -> IrResult<()> {
        let mut module = Module::dynamic("memory")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (), _>("f", Linkage::External)?;
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let builder = crate::IrBuilder::at_end(&mut key, entry)?;
        let ty = ir.i32_type();
        let core = ir.core_ref();
        let before = core.edit_revision.get();
        let ptr = builder.alloca(ty, "ptr")?;
        assert_eq!(core.edit_revision.get(), before + 1);
        core.edit_revision.set(u64::MAX);
        assert!(matches!(
            builder.alloca(ty, "refused"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            builder.gep(ty, ptr, [ty.const_int(1i32).as_dyn()], "refused"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            builder.int_load::<i32, _, _>(ptr, "refused"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            builder.store(ty.const_zero(), ptr),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(!ir.resolve(ptr)?.as_erased().has_uses()?);
        core.edit_revision.set(before + 1);
        let value = builder.int_load::<i32, _, _>(ptr, "refused")?;
        assert_eq!(ir.resolve(value)?.name().as_deref(), Some("refused"));
        builder.store(value, ptr)?;
        assert_eq!(core.edit_revision.get(), before + 3);
        builder.ret(value)?;
        module.verify().map(|_| ())
    }

    /// llvmkit-specific. A revision refusal must precede changes to
    /// Function::Function, Value::setNameImpl and the first block or
    /// parameter binding of a compound declaration.
    #[test]
    fn exhausted_revision_preserves_declarations_and_names() -> IrResult<()> {
        let mut module = Module::dynamic("name-revision")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i32_type().as_type();
        let signature = ir.function_type(ir.void_type(), [ty])?;
        let id = key
            .globals()
            .add_function_dyn("f", signature, Linkage::External)?;
        let f = ir.resolve(id)?;
        let arg = f.param(0)?;
        arg.set_name(&mut key, "x")?;
        let core = ir.core_ref();
        let count = core.context().value_count();
        core.edit_revision.set(u64::MAX);
        assert!(matches!(
            key.globals()
                .function_builder::<crate::Dyn, _>("g", signature)
                .param_name(0, "x")
                .build(),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            f.set_name(&mut key, "g"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert!(matches!(
            arg.clear_name(&mut key),
            Err(IrError::EditRevisionExhausted)
        ));
        let builder = crate::IrBuilder::new_for::<crate::Dyn>(&mut key);
        assert!(matches!(
            builder.append_block_with_named_params(f, [(ty, "x")], "x"),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(core.context().value_count(), count);
        assert_eq!(ir.function_dyn("f"), Some(id));
        assert_eq!(ir.function_dyn("g"), None);
        assert_eq!(arg.name().as_deref(), Some("x"));
        assert_eq!(f.basic_blocks()?.len(), 0);
        assert!(f.data().symbol_table.lookup("x1").is_none());
        core.require_coherent()?;
        core.edit_revision.set(u64::MAX - 1);
        let (block, params) = builder.append_block_with_named_params(f, [(ty, "x")], "x")?;
        assert_eq!(block.name().as_deref(), Some("x1"));
        assert_eq!(params[0].name().as_deref(), Some("x2"));
        core.require_coherent()
    }

    /// llvmkit-specific. LLVM IRBuilderBase::Insert cannot exhaust an
    /// edit revision. PHI and return insertion use distinct placements.
    #[test]
    fn head_and_tail_refuse_exhaustion_before_linking() -> IrResult<()> {
        let mut module = Module::dynamic("head-tail")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i32_type();
        let signature = ir.function_type(ty, [ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", signature, Linkage::External)?;
        let view = ir.resolve(f)?;
        let x = view.param(0)?.as_erased();
        let entry = view.append_basic_block(&mut key, "entry")?;
        let builder = crate::IrBuilder::at_end(&mut key, entry)?;
        let original = ir.to_string();
        ir.core_ref().edit_revision.set(u64::MAX);
        let phi = builder.int_phi_dyn(ty.as_dyn(), "refused");
        let ret = builder.ret(x);
        assert!(matches!(phi, Err(IrError::EditRevisionExhausted)));
        assert!(matches!(ret, Err(IrError::EditRevisionExhausted)));
        assert!(!x.has_uses()?);
        assert_eq!(original, ir.to_string());
        ir.core_ref().require_coherent()
    }

    /// llvmkit-specific. LLVM IRBuilderBase::Insert has no module
    /// recovery state or finite analysis revision to admit before insertion.
    #[test]
    fn void_producers_report_only_publication_failures() -> IrResult<()> {
        use crate::{FenceOrdering, PublicationError, SyncScope};
        let mut module = Module::dynamic("void")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let view = ir.resolve(f)?;
        let entry = view.append_basic_block(&mut key, "entry")?;
        let other = view.append_basic_block(&mut key, "other")?;
        let builder = crate::IrBuilder::at_end(&mut key, entry)?;
        let original = ir.to_string();
        ir.core_ref().edit_revision.set(u64::MAX);
        assert!(matches!(
            builder.fence(FenceOrdering::Acquire, SyncScope::System, ""),
            Err(PublicationError::RevisionExhausted)
        ));
        assert!(matches!(
            builder.ret_void(),
            Err(PublicationError::RevisionExhausted)
        ));
        assert_eq!(original, ir.to_string());
        let builder = crate::IrBuilder::at_end(&mut key, other)?;
        ir.core_ref().edit_revision.set(0);
        let _partial = ir.core_ref().begin_semantic_edit()?;
        assert!(matches!(
            builder.unreachable(),
            Err(PublicationError::Interrupted)
        ));
        Ok(())
    }

    /// llvmkit-specific. Value::sortUseList in llvm/include/llvm/IR/Value.h
    /// sorts only operand uses. Admission, comparator failure and exhaustion
    /// all precede publication, even under a shared dynamic brand.
    #[test]
    fn use_order_checks_owner_and_publishes_only_real_changes() -> IrResult<()> {
        use crate::{PublicationError, UseListEditError, UseListOrderError};
        use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

        let mut module = Module::dynamic("use-order")?;
        let mut other = Module::dynamic("foreign")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i32_type();
        let signature = ir.function_type(ir.void_type(), [ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", signature, Linkage::External)?;
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let x: crate::IntValue<'_, i32, _> = ir.resolve(f)?.param(0)?.try_into()?;
        let b = crate::IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
        b.int_add(x, 1_i32, "a")?;
        b.int_add(x, 2_i32, "b")?;
        b.ret_void()?;
        let value = x.as_erased();
        let names = || {
            value
                .users()
                .expect("coherent test value")
                .map(|user| user.name().unwrap())
                .collect::<Vec<_>>()
        };
        let before = ir.as_view().analysis_revision();
        assert_eq!(names(), ["b", "a"]);
        assert_eq!(
            value.sort_use_list_by(&mut other.layout_token(), |_, _| core::cmp::Ordering::Equal),
            Err(UseListEditError::ForeignLayoutToken)
        );
        let interrupted = catch_unwind(AssertUnwindSafe(|| {
            value.sort_use_list_by(&mut key, |_, _| resume_unwind(Box::new(())))
        }));
        assert!(interrupted.is_err());
        assert_eq!(value.sort_use_list(&mut key, &[0, 1]), Ok(()));
        assert_eq!(names(), ["b", "a"]);
        assert!(ir.as_view().matches_analysis_revision(before));
        let slot = value.slot_trusting_same_module();
        let core = ir.core_ref();
        // Simulate an independent publisher changing the observed edges.
        let result = value.sort_use_list_by(&mut key, |_, _| {
            let edit = core.begin_semantic_edit().unwrap();
            let mut uses = core.context().use_list_of(slot).borrow().to_vec();
            uses.reverse();
            edit.replace_use_order(slot, uses);
            edit.complete();
            core::cmp::Ordering::Equal
        });
        assert_eq!(result, Err(UseListEditError::ChangedDuringComparison));
        assert_eq!(names(), ["a", "b"]);
        assert!(!ir.as_view().matches_analysis_revision(before));

        core.edit_revision.set(u64::MAX - 1);
        assert_eq!(value.sort_use_list(&mut key, &[1, 0]), Ok(()));
        assert_eq!(core.edit_revision.get(), u64::MAX);
        assert_eq!(names(), ["b", "a"]);
        assert_eq!(
            value.sort_use_list(&mut key, &[1, 0]),
            Err(UseListOrderError::Edit(UseListEditError::Publication(
                PublicationError::RevisionExhausted
            )))
        );
        assert_eq!(names(), ["b", "a"]);
        core.require_coherent()
    }

    /// llvmkit-specific. ConstantArray::get (llvm/lib/IR/Constants.cpp)
    /// materializes a user outside the function body. An unwind registering
    /// its second operand must prevent any later semantic publication.
    #[test]
    fn interrupted_constant_use_publication_restricts_the_owner() -> IrResult<()> {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        let mut module = Module::dynamic("constant-interruption")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i32_type();
        let array = ir.array_type(ty, 2)?;
        let first = ty.const_int(1i32).as_erased();
        let second = ty.const_int(2i32).as_erased();
        let context = ir.core_ref().context();
        let before = ir.as_view().analysis_revision();
        let (_, publication) = key.constants().admit_user()?;
        let held = context
            .use_list_of(second.slot_trusting_same_module())
            .borrow();
        let result = catch_unwind(AssertUnwindSafe(|| {
            publication.intern_constant_aggregate(
                array.as_type().slot_trusting_same_module(),
                Box::new([
                    first.slot_trusting_same_module(),
                    second.slot_trusting_same_module(),
                ]),
            )
        }));
        drop(held);
        assert!(result.is_err());
        assert_eq!(first.stored_use_count(), 1);
        assert_eq!(second.stored_use_count(), 0);
        assert!(matches!(
            first.num_uses(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(!ir.as_view().matches_analysis_revision(before));
        assert_eq!(
            first.sort_use_list(&mut key, &[0]),
            Err(crate::UseListOrderError::Edit(
                crate::UseListEditError::Publication(crate::PublicationError::Interrupted)
            ))
        );
        assert!(matches!(module.verify(), Err(IrError::MutationInterrupted)));
        Ok(())
    }

    /// llvmkit-specific analysis accounting. LLVM ConstantFolder::FoldGEP
    /// can create an interned expression and uses without inserting a GEP.
    #[test]
    fn folded_gep_publishes_constant_uses_once_without_a_body_write() -> IrResult<()> {
        let mut module = Module::dynamic("constant-uses")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i32_type();
        let global = key.globals().add_global("g", ty.const_zero())?;
        let base = crate::PointerValue::<crate::SpaceDyn, _>::try_from(
            ir.resolve(global)?.as_global_constant_ptr().as_erased(),
        )?;
        let f = key
            .globals()
            .add_typed_function::<i32, (), _>("f", Linkage::External)?;
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let builder = crate::IrBuilder::at_end(&mut key, entry)?;
        let before = ir.as_view().analysis_revision();
        let index = ty.const_int(1i32).as_dyn();
        let folded = builder.gep(ty, base, [index], "a")?;
        let after = ir.as_view().analysis_revision();
        assert_eq!(before.edit, after.edit);
        assert!(before != after);
        assert_eq!(base.as_erased().num_uses()?, 1);
        assert_eq!(builder.gep(ty, base, [index], "b")?, folded);
        assert!(after == ir.as_view().analysis_revision());
        assert_eq!(base.as_erased().num_uses()?, 1);
        assert_eq!(builder.insert_block().instructions()?.count(), 0);
        builder.ret(ty.const_zero())?;
        module.verify().map(|_| ())
    }

    /// llvmkit-specific capacity check. The type, typed-pointer and value
    /// tables use usize indices. An existing slot must survive conversion.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn arena_slots_preserve_indices_beyond_the_u32_boundary() {
        let index = usize::try_from(u32::MAX).unwrap();
        assert_eq!(ValueSlot::from_index(index).arena_index(), index);
        assert_eq!(TypeSlot::from_index(index).arena_index(), index);
        assert_eq!(
            crate::r#type::TypedPointerSlot::from_index(index).table_index(),
            index
        );
    }

    /// llvmkit-specific interruption lock for llvm/include/llvm/IR/PassManagerImpl.h,
    /// PassManager::run. Catching an unwind within the callback cannot make
    /// either the interrupted edit or a second editor available as a success.
    #[test]
    fn interrupted_pass_edits_reject_reentry() -> IrResult<()> {
        use crate::{
            Analyses, FunctionPhases, ModulePhases, RecoveredModule, iterative_function,
            iterative_module, run_function_pass_recover, run_module_pass_recover,
        };
        use std::panic::{AssertUnwindSafe, catch_unwind};

        fn interrupt(module: ModuleView<'_, DynBrand>) {
            let core = module.core_ref();
            let fault = catch_unwind(AssertUnwindSafe(|| -> IrResult<()> {
                let edit = core.begin_semantic_edit()?;
                *core.source_filename.write(&edit) = Some("partial".into());
                panic!("interrupted publication");
            }));
            assert!(fault.is_err());
        }

        let mut owned = Module::dynamic("function-edit").expect("create test module");
        let mut layout = owned.layout_token();
        let ir = layout.module();
        let f = layout
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let block = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
        crate::IrBuilder::at_end(&mut layout, block)?.ret_void()?;
        let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
            let result = phases.edit(|editor| {
                interrupt(editor.module());
                Ok(())
            });
            assert!(matches!(result, Err(IrError::MutationInterrupted)));
            let again = phases.edit::<()>(|_| panic!("entered an interrupted function"));
            assert!(matches!(again, Err(IrError::MutationInterrupted)));
            Ok(())
        });
        let mut analyses = Analyses::new();
        let error =
            run_function_pass_recover(pass, owned.verify()?, f.as_function(), &mut analyses)
                .expect_err("the owner remains interrupted");
        assert!(matches!(error.module, RecoveredModule::Interrupted(_)));

        let pass = iterative_module(|phases: &mut ModulePhases<'_, '_, '_, DynBrand>| {
            let result = phases.edit(|editor| {
                interrupt(editor.module());
                Ok(())
            });
            assert!(matches!(result, Err(IrError::MutationInterrupted)));
            let again = phases.edit::<()>(|_| panic!("entered an interrupted module"));
            assert!(matches!(again, Err(IrError::MutationInterrupted)));
            Ok(())
        });
        let module = Module::dynamic("module-edit")
            .expect("create test module")
            .verify()?;
        let error = run_module_pass_recover(pass, module, &mut analyses)
            .expect_err("the owner remains interrupted");
        assert!(matches!(error.module, RecoveredModule::Interrupted(_)));
        Ok(())
    }

    /// llvmkit-specific owner-side interruption lock. The closest upstream
    /// insertion reference is `llvm/include/llvm/IR/IRBuilder.h::IRBuilderBase::Insert`.
    #[test]
    fn interrupted_emission_cannot_publish_verification() -> IrResult<()> {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let mut owned = Module::dynamic("interruption")?;
        let mut key = owned.layout_token();
        let module = key.module();
        let core = module.core_ref();
        core.edit_revision.set(u64::MAX);
        assert!(matches!(
            core.begin_semantic_edit(),
            Err(IrError::EditRevisionExhausted),
        ));
        assert!(core.require_coherent().is_ok());
        core.edit_revision.set(0);
        core.begin_semantic_edit()?.complete();
        assert_eq!(core.edit_revision.get(), 1);
        let result = catch_unwind(AssertUnwindSafe(|| -> IrResult<()> {
            let edit = core.begin_semantic_edit()?;
            // Mutate storage directly inside the pending edit. A second
            // public admission must already refuse the interrupted state.
            *core.source_filename.write(&edit) = Some("partial".into());
            assert!(matches!(
                key.globals().add_global("nested", 1i32),
                Err(IrError::MutationInterrupted)
            ));
            panic!("interrupted emission");
        }));
        assert!(result.is_err());
        assert_eq!(core.edit_revision.get(), 2);
        assert!(matches!(
            key.clear_target_triple(),
            Err(crate::PublicationError::Interrupted),
        ));
        module.as_view().discard_verification();
        assert!(matches!(
            module.as_view().verify_for_pass(),
            Err(IrError::MutationInterrupted),
        ));
        assert!(matches!(owned.verify(), Err(IrError::MutationInterrupted)));
        Ok(())
    }
}

fn reject_reserved_intrinsic_name(name: &str) -> IrResult<()> {
    match resolve_intrinsic_name(name) {
        IntrinsicNameResolution::NonIntrinsic => Ok(()),
        IntrinsicNameResolution::UnknownIntrinsic => Err(IrError::UnknownIntrinsic {
            name: name.to_owned(),
        }),
        IntrinsicNameResolution::Known(_) => Err(IrError::ReservedIntrinsicName {
            name: name.to_owned(),
        }),
    }
}

/// A struct body's element slots, each admitted against `owner` and then
/// checked as a struct element, in order: a type from another module is
/// [`IrError::ForeignType`] before its kind is read, and one
/// `StructType::isValidElementType` refuses is
/// [`IrError::InvalidTypeComponent`] naming its index.
///
/// Stricter than upstream on purpose: `StructType::get` and
/// `StructType::setBody` check no element (only `LLParser::parseStructBody`
/// does); `docs/divergences.md` records why.
fn struct_element_slots<'ctx, B, I, T>(owner: ModuleId, elements: I) -> IrResult<Box<[TypeSlot]>>
where
    B: ModuleBrand + 'ctx,
    I: IntoIterator<Item = T>,
    T: IrType<'ctx, B>,
{
    elements
        .into_iter()
        .enumerate()
        .map(|(index, element)| {
            let element = element.as_type();
            // Boundary: each caller element, admitted against this module.
            let slot = element.slot_in(owner)?;
            require_component(TypePosition::StructElement { index }, element)?;
            Ok(slot)
        })
        .collect()
}

// --------------------------------------------------------------------------
// ModuleId
// --------------------------------------------------------------------------

/// Globally-unique module identifier. Assigned at construction by an
/// atomic counter; never reused within a process.
///
/// Handles pack this tag alongside an arena index. After assigning
/// `u64::MAX` the allocator permanently returns [`ModuleIdExhausted`],
/// so a stale handle can never refer to a successor module.
///
/// Ordered by allocation: the counter is monotone, so `a < b` means `a`'s
/// module was constructed first. That is what makes the id family's
/// `(tag, slot)` ordering deterministic enough to key a `BTreeMap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleId(NonZeroU64);

static LAST_MODULE_ID: AtomicU64 = AtomicU64::new(0);

impl ModuleId {
    /// Reserve the successor of the last issued identity. The count starts
    /// at zero and the checked addition refuses once every tag is issued.
    /// Relaxed ordering suffices because allocation publishes no other data.
    fn fresh(issued: &AtomicU64) -> Result<Self, ModuleIdExhausted> {
        let mut last = issued.load(Ordering::Relaxed);
        loop {
            let id = last
                .checked_add(1)
                .and_then(NonZeroU64::new)
                .ok_or(ModuleIdExhausted)?;
            match issued.compare_exchange_weak(last, id.get(), Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => return Ok(Self(id)),
                Err(current) => last = current,
            }
        }
    }

    /// Raw integer value. Useful for diagnostics.
    #[inline]
    pub fn as_u64(self) -> u64 {
        self.0.get()
    }
}

// --------------------------------------------------------------------------
// Module brands and verification state
// --------------------------------------------------------------------------

/// Marker for a module identity brand.
///
/// A brand is the *compile-time* half of module identity: handles minted by a
/// [`Module`] carry its brand, so an API that takes two same-brand handles
/// rejects a cross-module mix-up at type-check time. The *runtime* half is the
/// [`ModuleId`] tag every stored id also carries, and it is checked
/// independently. A brand is therefore a **hygiene device, not a soundness
/// boundary**: the worst a strange brand type can do is collapse a compile-time
/// rejection into the runtime [`ModuleId`] check, which still refuses the
/// operation.
///
/// The trait is deliberately **empty and unsealed** — any type may be a brand:
///
/// - a *named* brand for a module a program builds exactly once
///   ([`Module::branded`]);
/// - a fresh unnameable brand per expansion site
///   ([`module_new!`](crate::module_new));
/// - [`DynBrand`] when a program needs many modules of the same static shape
///   and is content with the runtime tag alone.
///
/// No code path in this crate ever constructs a `B` or calls a method on one:
/// every occurrence of the brand in a data structure is
/// `Invariant<B>` = `PhantomData<fn(B) -> B>`, which is inhabited-free,
/// invariant in `B`, and `Send + Sync` whatever `B` is.
///
/// # No supertraits — a brand is a bare unit struct
///
/// ```
/// struct LiftedBin;
/// impl llvmkit_ir::ModuleBrand for LiftedBin {}
/// ```
///
/// The trait demands nothing of the type: no derives, no `Copy`, no `Debug`.
/// Until 0.0.4 froze, it carried `Copy + Debug + Eq + Hash` — not because any
/// code called those methods on a brand (none ever did), but because the
/// brand-generic containers used std `#[derive]`, and a std derive on a
/// generic type emits `where B: Clone` / `B: Debug` / … bounds whether or not
/// `B` appears in a position that needs them. Those containers now use the
/// `Branded` derive from `llvmkit-macros`, which copies each type's generics
/// verbatim and adds no bounds, so the requirement disappeared. Deriving
/// traits on your brand type remains legal — just never required.
///
/// # Why `'static` *is* a supertrait
///
/// The uniqueness registry behind [`Module::branded`] keys brands by
/// [`TypeId`], which requires `'static`. Every brand is therefore `'static`,
/// and the bound lives here rather than being repeated on each registering
/// constructor. A brand is a pure marker — it names a module, it does not
/// borrow one — so `'static` costs a user nothing.
pub trait ModuleBrand: 'static {}

/// Brand for modules that opt out of compile-time identity separation.
///
/// `DynBrand` is **exempt from the uniqueness registry**. Multiple
/// `Module<DynBrand>` values may be live at once, they may be collected in
/// a `Vec`, and they are separated from one another only by the runtime
/// [`ModuleId`] tag. Reach for it when the module count is dynamic — a loop
/// over translation units, a worker pool, a `Vec` of modules — where no single
/// static type could name each module individually.
///
/// The trade is exactly the compile-time half of identity: a handle from one
/// `DynBrand` module and a handle from another have the *same* type, so a
/// mix-up surfaces as an [`IrError::ForeignValueId`] at run time instead of a
/// type error at compile time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct DynBrand;
impl ModuleBrand for DynBrand {}

/// A brand the registry keeps to one live module — every brand but
/// [`DynBrand`].
///
/// Code bounded `B: UniqueBrand` may rely on two live view handles of brand
/// `B` (a struct value, an [`IrBuilder`](crate::IrBuilder)) belonging to the
/// same module, so a check that a value comes from the builder's module cannot
/// fail between them and need not be made. Storable ids are not covered: an id
/// outlives its module, and a brand is issued again once its module drops.
///
/// # Why implementing it is safe
///
/// Module storage is created in exactly two places: `Module::registered`,
/// behind [`Module::branded`] and [`Module::branded_once`], which claims the
/// brand in the process-wide registry — at most one live module per brand —
/// before it hands the module out; and [`Module::dynamic`], whose brand is
/// [`DynBrand`]. Neither `Module` nor its storage is `Clone`. So for any brand
/// but `DynBrand` the claim is true, and the orphan rule stops another crate
/// implementing this trait for `DynBrand`. The premise is guarded by
/// `tests/module_construction_drift.rs`, which fails if module storage gains
/// another constructor or a clone.
///
/// [`module_new!`](crate::module_new) implements it for the brand it mints; a
/// hand-written brand opts in with one line:
///
/// ```
/// use llvmkit_ir::{Module, ModuleBrand, UniqueBrand};
///
/// struct Lifted;
/// impl ModuleBrand for Lifted {}
/// impl UniqueBrand for Lifted {}
///
/// fn unique<B: UniqueBrand>(_: &Module<B>) {}
/// unique(&Module::branded::<Lifted, _>("lifted").expect("the brand is free"));
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` can name more than one live module",
    note = "in brand-generic code, add `B: UniqueBrand`; for a `Module::dynamic` \
            module, use the `try_` form, which checks"
)]
pub trait UniqueBrand: ModuleBrand {}

/// Module state before successful structural verification.
#[derive(Debug)]
pub enum Unverified {}

/// Module state after successful structural verification.
#[derive(Debug)]
pub enum Verified {}

pub(super) type Invariant<T> = PhantomData<fn(T) -> T>;

// --------------------------------------------------------------------------
// Brand uniqueness registry
// --------------------------------------------------------------------------

/// Liveness of one registered brand type.
enum BrandState {
    /// A live [`Module`] holds this brand right now.
    InUse,
    /// A [`Module::branded_once`] module held this brand and has been dropped.
    /// Permanent: no successor may ever claim the brand again, so a `'static`
    /// id minted by the dead module can never be replayed against a live one.
    Retired,
}

/// Process-global brand registry: at most one live [`Module`] per brand type.
///
/// [`DynBrand`] never appears here — it is registry-exempt by construction,
/// because [`Module::dynamic`] does not call [`BrandGuard::claim`].
static BRANDS: LazyLock<Mutex<HashMap<TypeId, BrandState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Lock the registry, recovering from poisoning.
///
/// Recovery is sound here because every critical section is a *single* map
/// operation: there is no intermediate state in which the map could be
/// observed, so a panic elsewhere in the process cannot have left the map
/// half-updated. (In practice the sections cannot panic at all — hashing a
/// [`TypeId`] and inserting into a `HashMap` are infallible — but recovering
/// keeps a poisoned mutex from bricking every later module construction.)
fn lock_brands() -> MutexGuard<'static, HashMap<TypeId, BrandState>> {
    BRANDS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// RAII claim on one brand type, held by the [`Module`] that owns the brand.
///
/// The guard is created by [`claim`](Self::claim) and immediately **defused
/// into the module** — moved into `Module::registration`, so the module's own
/// storage is what keeps the claim alive. Releasing is therefore driven by the
/// guard's [`Drop`], which runs on a normal drop *and* on unwind.
///
/// `Drop` lives here rather than on [`Module`] on purpose: the typestate
/// transitions ([`Module::verify`], [`Module::unverify`]) move fields out of
/// `self`, and moving out of a type that implements `Drop` is `E0509`. A
/// `Drop` field is fine — only a `Drop` *impl on the outer struct* forbids the
/// move — so the guard rides along through every transition untouched.
///
/// Storing the brand as [`Invariant<B>`] (never `PhantomData<B>`) is what keeps
/// the guard — and hence [`Module`] — `Send` and `Sync` no matter what type the
/// user picked for `B`, while leaving `B` invariant.
struct BrandGuard<B> {
    /// The claimed key. Captured at claim time, so `Drop` needs no `B: 'static`.
    brand: TypeId,
    /// `true` for [`Module::branded_once`]: retire instead of releasing.
    retire_on_drop: bool,
    _brand: Invariant<B>,
}

impl<B> BrandGuard<B> {
    /// Claim `B` and reserve its runtime identity. A rejected brand consumes
    /// no identity, and exhaustion leaves a free brand unregistered.
    ///
    /// The critical section uses one map operation. The `entry`
    /// lookup *is* the check-and-set — there is no `contains_key` followed by a
    /// second `insert`, and therefore no window in which two threads could both
    /// observe the brand as free.
    ///
    /// No user code runs inside the section: `B` is only ever fed to
    /// [`TypeId::of`] and [`core::any::type_name`], both of which are compiler
    /// intrinsics, and both are evaluated *before* the lock is taken.
    fn claim(issued: &AtomicU64) -> Result<(Self, ModuleId), BrandError>
    where
        B: ModuleBrand,
    {
        let brand = TypeId::of::<B>();
        let name = core::any::type_name::<B>();
        match lock_brands().entry(brand) {
            Entry::Occupied(slot) => match slot.get() {
                BrandState::InUse => Err(BrandError::InUse { brand: name }),
                BrandState::Retired => Err(BrandError::Retired { brand: name }),
            },
            Entry::Vacant(slot) => {
                let id = ModuleId::fresh(issued)?;
                slot.insert(BrandState::InUse);
                let guard = Self {
                    brand,
                    retire_on_drop: false,
                    _brand: PhantomData,
                };
                Ok((guard, id))
            }
        }
    }
}

impl<B> Drop for BrandGuard<B> {
    /// Release the claim — one map operation, same as [`claim`](Self::claim).
    ///
    /// There is deliberately **no** way to release a claim without dropping the
    /// guard. A force-unregister API would let a fresh module take a brand
    /// whose predecessor is still alive, so `'static` handles of two different
    /// generations would share one type — demoting the compile-time guarantee
    /// to the runtime [`ModuleId`] check. Correspondingly,
    /// [`core::mem::forget`]ting or otherwise leaking a module skips this
    /// `Drop` and leaves the brand `InUse` forever: leaking is an implicit
    /// [`Module::branded_once`], which is deterministic and safe.
    fn drop(&mut self) {
        let mut brands = lock_brands();
        if self.retire_on_drop {
            brands.insert(self.brand, BrandState::Retired);
        } else {
            brands.remove(&self.brand);
        }
    }
}

/// Construct a module under a brand type **generated at this expansion site**.
///
/// The macro expands to a block that declares a fresh `struct`, implements
/// [`ModuleBrand`] for it, and hands it to [`Module::branded`]. Because the
/// struct is declared *inside* the block it is unnameable from anywhere else,
/// so no other code can spell the brand. It is the ergonomic descendant of the
/// generative lifetime brand this crate used to mint from a callback, but on an
/// owned, movable token rather than one pinned to the callback's frame.
///
/// ```
/// use llvmkit_ir::{BrandError, module_new};
///
/// let m = module_new!("lifted")?;
/// assert_eq!(m.name(), "lifted");
///
/// // A second expansion site is a *different* brand, so both are live at once.
/// let other = module_new!("other")?;
/// assert_ne!(m.id(), other.id());
/// # Ok::<(), BrandError>(())
/// ```
///
/// # One brand per expansion *site*, not per evaluation
///
/// The brand is minted where the macro is *written*, not each time control
/// reaches it. A `module_new!` inside a loop therefore asks for the same brand
/// on every iteration, and the second iteration fails with
/// [`BrandError::InUse`] while the first module is still alive:
///
/// ```
/// use llvmkit_ir::{BrandError, Module, module_new};
///
/// let mut held = Vec::new();
/// for i in 0..2 {
///     match module_new!(format!("m{i}")) {
///         Ok(m) => held.push(m),
///         Err(e) => assert!(matches!(e, BrandError::InUse { .. })),
///     }
/// }
/// assert_eq!(held.len(), 1);
///
/// // For a dynamic number of modules, use the registry-exempt brand instead.
/// let all: Vec<_> = (0..2).map(|i| Module::dynamic(format!("m{i}")))
///     .collect::<Result<_, _>>()?;
/// assert_eq!(all.len(), 2);
/// # Ok::<(), llvmkit_ir::ModuleIdExhausted>(())
/// ```
///
/// (Dropping each module before the next iteration also works, since a
/// non-retired brand is released on drop — but a `Vec` of them cannot.)
#[macro_export]
macro_rules! module_new {
    ($name:expr $(,)?) => {{
        // The doubled braces are load-bearing. `macro_rules!` hygiene protects
        // local *variables*, not *item* names, so this `struct` would otherwise
        // land in the caller's scope under a nameable, collision-prone name.
        // The block scope is the whole mechanism that makes the brand unnameable
        // and distinct per expansion site.
        struct __LlvmkitGeneratedBrand;
        impl $crate::ModuleBrand for __LlvmkitGeneratedBrand {}
        // The registry keeps this brand to the one module made below.
        impl $crate::UniqueBrand for __LlvmkitGeneratedBrand {}
        $crate::Module::branded::<__LlvmkitGeneratedBrand, _>($name)
    }};
}

// --------------------------------------------------------------------------
// ModuleRef helper
// --------------------------------------------------------------------------

/// State-erased reference to a module's storage.
///
/// The reference carries the invariant module brand `B`, but it points at
/// crate-private `ModuleCore` storage rather than a `Module<..., State>` token,
/// so handles do not borrow the verification state.
///
/// # Why this is not [`ModuleView`]
///
/// The two are **representationally identical** — both are
/// `(&'ctx ModuleCore, Invariant<B>)` — and cycle E considered merging them.
/// They are kept apart because they differ in *capability*, which in this crate
/// is what a type is for:
///
/// - `ModuleRef` is the **storage pointer**. It is the `module` field embedded
///   in every borrowing handle, and its entire public surface is
///   [`id`](Self::id). It says "I can find the arena", nothing more.
/// - [`ModuleView`] is the **read capability**. It is what a user receives from
///   a handle's `module()` accessor, and it carries the full read surface plus
///   all 35 type constructors.
///
/// A function that takes a `ModuleRef` is therefore stating that it only needs
/// to resolve slots — not that it may read the module or intern new types. That
/// is the same capability-by-type pattern the crate uses for
/// [`Instruction`](crate::Instruction) versus
/// [`InstructionView`](crate::InstructionView) (one value, two capabilities) and
/// for [`Module<B, Verified>`](Module) versus `Module<B, Unverified>` (one
/// storage, two capabilities). Identical layout with a different method set is
/// how Rust encodes a capability grade; it is not accidental duplication.
///
/// The "one concept, one representation" principle in the README is about not
/// implementing a *concept* twice, which is not what these do: there is exactly
/// one module-storage concept here, exposed at two capability grades.
///
/// # Capability
///
/// The third parameter is the [`Capability`] every handle embedding this
/// reference inherits: [`Mutable`] when it was minted from
/// `&Module<B, Unverified>`, [`ReadOnly`] from a `Module<B, Verified>`, a
/// [`ModuleView`] or a read-only pass context. It is phantom, and equality and
/// hashing ignore it: they read the module's id alone.
pub struct ModuleRef<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    core: &'ctx ModuleCore,
    _brand: Invariant<B>,
    _capability: PhantomData<C>,
}

impl<B: ModuleBrand, C: Capability> Clone for ModuleRef<'_, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: ModuleBrand, C: Capability> Copy for ModuleRef<'_, B, C> {}

impl<'ctx, B: ModuleBrand> ModuleRef<'ctx, B, ReadOnly> {
    /// A reference to `core`, at [`ReadOnly`] (R11): a bare core proves no
    /// authority, so a [`Mutable`] reference comes only from an unverified
    /// module ([`Module::capability_ref`]) or the marked door
    /// ([`Self::mutable_at_marked_boundary`]).
    #[inline]
    pub(super) fn new(core: &'ctx ModuleCore) -> Self {
        Self {
            core,
            _brand: PhantomData,
            _capability: PhantomData,
        }
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> ModuleRef<'ctx, B, C> {
    /// Drop to read-only. Always sound: reading is a subset of mutating.
    #[inline]
    pub fn read_only(self) -> ModuleRef<'ctx, B, ReadOnly> {
        ModuleRef {
            core: self.core,
            _brand: PhantomData,
            _capability: PhantomData,
        }
    }

    /// This module's read-only view, the public surface of a reference: what
    /// a hand-written [`FunctionParam`](crate::FunctionParam) names its type
    /// through.
    #[inline]
    pub fn as_view(self) -> ModuleView<'ctx, B> {
        ModuleView {
            core: self.core,
            _brand: PhantomData,
        }
    }

    /// Crate-internal: the one door from any capability to [`Mutable`]. Sound
    /// only where the caller holds mutation authority over this very module —
    /// a real `&Module<B, Unverified>` it has compared with [`Self::id`], or a
    /// builder built from one. Every call sits under a
    /// `// capability (proof): …` comment naming that authority;
    /// `tests/capability_door_drift.rs` fails on a call without one.
    #[inline]
    pub(crate) fn mutable_at_marked_boundary(self) -> ModuleRef<'ctx, B, Mutable> {
        ModuleRef {
            core: self.core,
            _brand: PhantomData,
            _capability: PhantomData,
        }
    }

    /// Borrow the underlying state-erased module storage.
    pub(super) fn module(self) -> &'ctx ModuleCore {
        self.core
    }

    /// Crate-internal: the owning module's arenas.
    #[inline]
    pub(super) fn context(self) -> &'ctx Context {
        self.core.context()
    }

    /// Owning module's [`ModuleId`].
    #[inline]
    pub fn id(self) -> ModuleId {
        self.core.id
    }

    /// Crate-internal: resolve a [`TypeSlot`] to its payload via the
    /// owning module's context.
    #[inline]
    pub(super) fn type_data(self, id: TypeSlot) -> &'ctx TypeData {
        self.core.context().type_data(id)
    }

    /// Crate-internal: resolve a [`ValueSlot`](crate::value::ValueSlot) to its
    /// payload via the owning module's context.
    #[inline]
    pub(super) fn value_data(self, id: ValueSlot) -> &'ctx ValueData {
        self.core.context().value_data(id)
    }

    /// Only call after admitting the owner. Slots are never recycled.
    #[inline]
    pub(super) fn require_live(self, slot: ValueSlot) -> IrResult<ValueSlot> {
        self.live_value_data(slot).map(|_| slot)
    }

    /// Liveness alone when an enclosing loan already checked coherence.
    #[inline]
    pub(super) fn retired(self, slot: ValueSlot) -> bool {
        self.value_data(slot).is_retired(self.context(), slot)
    }

    /// Check liveness and recover the payload with a single arena access.
    /// The owner must have been admitted before looking up the slot.
    #[inline]
    pub(super) fn live_value_data(self, slot: ValueSlot) -> IrResult<&'ctx ValueData> {
        self.core.require_coherent()?;
        self.live_value_data_in_coherent_module(slot)
    }

    /// The caller already admitted coherence and ownership.
    #[inline]
    pub(super) fn live_value_data_in_coherent_module(
        self,
        slot: ValueSlot,
    ) -> IrResult<&'ctx ValueData> {
        let data = self.value_data(slot);
        if data.is_retired(self.context(), slot) {
            return Err(IrError::ErasedValueId);
        }
        Ok(data)
    }

    /// Crate-internal: resolve a call site's
    /// [`CallAttributesSlot`](crate::instr_types::CallAttributesSlot) to the
    /// interned list via the owning module's context.
    #[inline]
    pub(super) fn call_attributes(
        self,
        slot: crate::instr_types::CallAttributesSlot,
    ) -> &'ctx crate::instr_types::CallAttributeData {
        self.core.context().call_attributes(slot)
    }

    /// Crate-internal: the comdat named `name`, at this reference's
    /// capability, or `None` when the module has none by that name. The one
    /// body behind `Module::comdat` and the global handles' `comdat()`, so a
    /// comdat keeps the capability of the route it was reached by.
    pub(crate) fn comdat(self, name: &str) -> Option<ComdatRef<'ctx, B, C>> {
        self.checked_comdat(name).ok().flatten()
    }

    /// The declaration path distinguishes interruption from absence.
    fn checked_comdat(self, name: &str) -> IrResult<Option<ComdatRef<'ctx, B, C>>> {
        self.core.require_coherent()?;
        let id = self.core.comdat_by_name.borrow().get(name).copied();
        Ok(id.map(|id| ComdatRef { module: self, id }))
    }

    /// Capture membership only after admitting the owner. The iterator can
    /// outlive this observation, so reading an initializer checks again.
    fn checked_globals(
        self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = GlobalVariable<'ctx, B, C>>
        + DoubleEndedIterator
        + FusedIterator
        + 'ctx,
    > {
        self.core.require_coherent()?;
        Ok(self.globals())
    }

    /// Storage walk for admitted readers and diagnostic formatting.
    pub(crate) fn globals(
        self,
    ) -> impl ExactSizeIterator<Item = GlobalVariable<'ctx, B, C>>
    + DoubleEndedIterator
    + FusedIterator
    + 'ctx
    where
        B: 'ctx,
    {
        let ids: Vec<ValueSlot> = self.core.globals.borrow().clone();
        ids.into_iter().map(move |id| {
            let value_data = self.value_data(id);
            GlobalVariable::from_parts_unchecked(id, self, value_data.ty)
        })
    }
}

impl<'ctx, B: ModuleBrand, C: CanMutate> ModuleRef<'ctx, B, C> {
    /// Crate-internal: this reference as [`Mutable`], by the [`CanMutate`]
    /// bound's proof rather than the door — what a mutator body bounded
    /// `C: CanMutate` hands to code that takes a `Mutable` reference.
    #[inline]
    pub(crate) fn proven_mutable(self) -> ModuleRef<'ctx, B, Mutable> {
        C::proven_mutable(self)
    }
}

// ---- Type constructors shared by `Module<B, Unverified>` and `ModuleView` ----
//
// One body each, minting at this reference's capability: the unverified
// module calls them on its `Mutable` reference, the view on its `ReadOnly` one,
// and crate code on the reference of the handle it starts from, so a type it
// mints keeps that handle's capability. Interning a type is
// preservation-neutral (see `ModuleView`'s constructor section), so the front
// ends differ only in what their handles may do.
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> ModuleRef<'ctx, B, C> {
    /// The descriptor of the intrinsic `name` names, provided `fn_ty` is its
    /// signature — minted at this reference's capability, so the caller's
    /// grade carries through (R12). `fn_ty` may be of either capability: it is
    /// admitted and compared by slot.
    pub(crate) fn intrinsic_descriptor_from_signature<FnTypeCapability: Capability>(
        self,
        name: &str,
        fn_ty: FunctionType<'ctx, B, FnTypeCapability>,
    ) -> IrResult<IntrinsicDescriptor<'ctx, B, C>> {
        // Boundary: the caller's function type, admitted against this module
        // before it is compared with the generated signature.
        let fn_ty_slot = fn_ty.as_type().slot_in(self.id())?;
        let id = match resolve_intrinsic_name(name) {
            IntrinsicNameResolution::Known(id) => id,
            IntrinsicNameResolution::UnknownIntrinsic => {
                return Err(IrError::UnknownIntrinsic {
                    name: name.to_owned(),
                });
            }
            IntrinsicNameResolution::NonIntrinsic => {
                return Err(IrError::InvalidOperation {
                    message: "not an intrinsic name",
                });
            }
        };
        let descriptor = descriptor_for_name(self, id, name)?;
        let expected = descriptor.function_type_ref(self)?;
        if expected.as_type().slot_trusting_same_module() != fn_ty_slot
            || descriptor.mangled_name()? != name
        {
            return Err(IrError::IntrinsicSignatureMismatch {
                name: name.to_owned(),
            });
        }
        Ok(descriptor)
    }

    /// `void`.
    pub(crate) fn void_type(self) -> VoidType<'ctx, B, C> {
        VoidType::new(self.core.ctx.void(), self)
    }

    /// `label`.
    pub(crate) fn label_type(self) -> LabelType<'ctx, B, C> {
        LabelType::new(self.core.ctx.label(), self)
    }

    /// `metadata`.
    pub(crate) fn metadata_type(self) -> MetadataType<'ctx, B, C> {
        MetadataType::new(self.core.ctx.metadata(), self)
    }

    /// `token`.
    pub(crate) fn token_type(self) -> TokenType<'ctx, B, C> {
        TokenType::new(self.core.ctx.token(), self)
    }

    /// `half`.
    pub(crate) fn half_type(self) -> FloatType<'ctx, Half, B, C> {
        FloatType::new(self.core.ctx.half(), self)
    }

    /// `bfloat`.
    pub(crate) fn bfloat_type(self) -> FloatType<'ctx, Bfloat, B, C> {
        FloatType::new(self.core.ctx.bfloat(), self)
    }

    /// `float` (32-bit IEEE 754).
    pub(crate) fn f32_type(self) -> FloatType<'ctx, f32, B, C> {
        FloatType::new(self.core.ctx.float(), self)
    }

    /// `double` (64-bit IEEE 754).
    pub(crate) fn f64_type(self) -> FloatType<'ctx, f64, B, C> {
        FloatType::new(self.core.ctx.double(), self)
    }

    /// `fp128`.
    pub(crate) fn fp128_type(self) -> FloatType<'ctx, Fp128, B, C> {
        FloatType::new(self.core.ctx.fp128(), self)
    }

    /// `x86_fp80`.
    pub(crate) fn x86_fp80_type(self) -> FloatType<'ctx, X86Fp80, B, C> {
        FloatType::new(self.core.ctx.x86_fp80(), self)
    }

    /// `ppc_fp128`.
    pub(crate) fn ppc_fp128_type(self) -> FloatType<'ctx, PpcFp128, B, C> {
        FloatType::new(self.core.ctx.ppc_fp128(), self)
    }

    /// `x86_amx`.
    pub(crate) fn x86_amx_type(self) -> Type<'ctx, B, C> {
        Type::new(self.core.ctx.x86_amx(), self)
    }

    /// `exnref`.
    pub(crate) fn wasm_exnref_type(self) -> Type<'ctx, B, C> {
        Type::new(self.core.ctx.wasm_exnref(), self)
    }

    /// `i1`.
    pub(crate) fn bool_type(self) -> IntType<'ctx, bool, B, C> {
        IntType::new(self.core.ctx.int_type(1), self)
    }

    /// `i8`.
    pub(crate) fn i8_type(self) -> IntType<'ctx, i8, B, C> {
        IntType::new(self.core.ctx.int_type(8), self)
    }

    /// `i16`.
    pub(crate) fn i16_type(self) -> IntType<'ctx, i16, B, C> {
        IntType::new(self.core.ctx.int_type(16), self)
    }

    /// `i32`.
    pub(crate) fn i32_type(self) -> IntType<'ctx, i32, B, C> {
        IntType::new(self.core.ctx.int_type(32), self)
    }

    /// `i64`.
    pub(crate) fn i64_type(self) -> IntType<'ctx, i64, B, C> {
        IntType::new(self.core.ctx.int_type(64), self)
    }

    /// `i128`.
    pub(crate) fn i128_type(self) -> IntType<'ctx, i128, B, C> {
        IntType::new(self.core.ctx.int_type(128), self)
    }

    /// Run-time-width integer type. Errors when `bits` falls outside
    /// `MIN_INT_BITS..=MAX_INT_BITS`.
    pub(crate) fn custom_width_int_type(self, bits: u32) -> IrResult<IntType<'ctx, IntDyn, B, C>> {
        if !(MIN_INT_BITS..=MAX_INT_BITS).contains(&bits) {
            return Err(IrError::InvalidIntegerWidth { bits });
        }
        Ok(IntType::new(self.core.ctx.int_type(bits), self))
    }

    /// Const-generic integer type. Const-evaluated range check at
    /// monomorphisation: `N` outside `MIN_INT_BITS..=MAX_INT_BITS` is a
    /// compile error.
    pub(crate) fn int_type_n<const N: u32>(self) -> IntType<'ctx, Width<N>, B, C> {
        const {
            assert!(
                N >= MIN_INT_BITS && N <= MAX_INT_BITS,
                "integer width N outside [MIN_INT_BITS, MAX_INT_BITS]",
            );
        }
        IntType::new(self.core.ctx.int_type(N), self)
    }

    /// Opaque pointer in address space `addr_space` (`0` = default). The space
    /// is a run-time number, so the type is marked [`SpaceDyn`](crate::SpaceDyn).
    pub(crate) fn ptr_type(
        self,
        addr_space: AddressSpace,
    ) -> PointerType<'ctx, crate::SpaceDyn, B, C> {
        PointerType::new(self.core.ctx.ptr_type(addr_space), self)
    }

    /// Opaque pointer in address space `N`, marked [`Space<N>`](crate::Space);
    /// `N` past 24 bits is [`address_space`]'s compile error.
    pub(crate) fn ptr_type_in<const N: u32>(self) -> PointerType<'ctx, crate::Space<N>, B, C> {
        PointerType::new(self.core.ctx.ptr_type(address_space::<N>()), self)
    }

    /// Typed pointer to `pointee` in `addr_space`. Mirrors
    /// `TypedPointerType::get`: its `isValidElementType` assert is
    /// [`require_component`]; a pointee of another module is refused with
    /// [`IrError::ForeignType`] first.
    pub(crate) fn typed_pointer_type<T>(
        self,
        pointee: T,
        addr_space: AddressSpace,
    ) -> IrResult<TypedPointerType<'ctx, B, C>>
    where
        T: IrType<'ctx, B>,
    {
        let pointee = pointee.as_type();
        // Boundary: the caller's pointee, admitted against this module.
        let slot = pointee.slot_in(self.id())?;
        require_component(TypePosition::PointerElement, pointee)?;
        Ok(TypedPointerType::new(
            self.core
                .ctx
                .typed_pointer_type(TypedPointeeSlot::Ir(slot), addr_space),
            self,
        ))
    }

    /// `[len x elem]`. Mirrors `ArrayType::get`: its `isValidElementType`
    /// assert is [`require_component`]; a type from another module is refused
    /// with [`IrError::ForeignType`] first.
    pub(crate) fn array_type<T>(
        self,
        elem: T,
        len: u64,
    ) -> IrResult<ArrayType<'ctx, ElemDyn, ArrLenDyn, B, C>>
    where
        T: IrType<'ctx, B>,
    {
        let elem = elem.as_type();
        // Boundary: the caller's element type, admitted against this module.
        let slot = elem.slot_in(self.id())?;
        require_component(TypePosition::ArrayElement, elem)?;
        Ok(ArrayType::new(self.core.ctx.array_type(slot, len), self))
    }

    /// Const-generic typed array `[N x E]`; `N == 0` is permitted.
    pub(crate) fn array_type_n<E, const N: usize>(self) -> ArrayType<'ctx, E, ArrLen<N>, B, C>
    where
        E: StaticVecElem<'ctx, B>,
    {
        let elem = E::element_ir_type(self);
        let id = self.core.ctx.array_type(
            elem.slot_trusting_same_module(),
            crate::array_len::static_len_u64(N),
        );
        ArrayType::new(id, self)
    }

    /// Const-generic typed vector `<N x E>`; `N == 0` is a compile error
    /// ([`lanes`]'s).
    pub(crate) fn vector_type_n<E, const N: u32>(self) -> VectorType<'ctx, E, Len<N>, B, C>
    where
        E: StaticVecElem<'ctx, B>,
    {
        let elem = E::element_ir_type(self);
        let id = self
            .core
            .ctx
            .fixed_vector_type(elem.slot_trusting_same_module(), lanes::<N>());
        VectorType::new(id, self)
    }

    /// Target extension type `target("name", type_params..., int_params...)`.
    ///
    /// Mirrors `TargetExtType::getOrError` (`lib/IR/Type.cpp`): the parameter
    /// counts a named target type's rule forbids are
    /// [`IrError::TargetExtTypeParameters`], `TargetExtType::checkParams`'s
    /// message, after each type parameter is admitted against this module
    /// ([`IrError::ForeignType`]). Upstream interns the type first and checks
    /// it after, so its second request for the same malformed type finds the
    /// interned one and answers it unchecked; refusing before interning leaves
    /// no malformed type in the arena, so every request is refused.
    pub(crate) fn target_ext_type<Name, I, T, J>(
        self,
        name: Name,
        type_params: I,
        int_params: J,
    ) -> IrResult<TargetExtType<'ctx, B, C>>
    where
        Name: Into<String>,
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
        J: IntoIterator<Item = u32>,
    {
        let name: String = name.into();
        let owner = self.id();
        let type_params = type_params
            .into_iter()
            // Boundary: each caller type parameter, admitted against this
            // module.
            .map(|t| t.as_type().slot_in(owner))
            .collect::<IrResult<Box<[TypeSlot]>>>()?;
        let int_params: Box<[u32]> = int_params.into_iter().collect();
        if let Some(rule) =
            TargetExtParameterRule::broken_by(&name, type_params.len(), int_params.len())
        {
            return Err(IrError::TargetExtTypeParameters { rule });
        }
        Ok(TargetExtType::new(
            self.core.ctx.target_ext_type(name, type_params, int_params),
            self,
        ))
    }

    /// Fixed `<lanes x elem>` vector. Mirrors `FixedVectorType::get`: its
    /// `NumElts > 0` assert is the [`NonZeroU32`], its `isValidElementType`
    /// assert is [`require_component`]; a type from another module is refused
    /// with [`IrError::ForeignType`] first.
    pub(super) fn vector_type<T>(
        self,
        elem: T,
        lanes: NonZeroU32,
    ) -> IrResult<VectorType<'ctx, ElemDyn, LenDyn, B, C>>
    where
        T: IrType<'ctx, B>,
    {
        let elem = elem.as_type();
        // Boundary: the caller's element type, admitted against this module.
        let slot = elem.slot_in(self.id())?;
        require_component(TypePosition::VectorElement, elem)?;
        Ok(VectorType::new(
            self.core.ctx.fixed_vector_type(slot, lanes),
            self,
        ))
    }

    /// Scalable `<vscale x min_lanes x elem>` vector. Mirrors
    /// `ScalableVectorType::get`: its `MinNumElts > 0` assert is the
    /// [`NonZeroU32`], its `isValidElementType` assert is
    /// [`require_component`]; a type from another module is refused with
    /// [`IrError::ForeignType`] first.
    pub(super) fn scalable_vector_type<T>(
        self,
        elem: T,
        min_lanes: NonZeroU32,
    ) -> IrResult<VectorType<'ctx, ElemDyn, LenDyn, B, C>>
    where
        T: IrType<'ctx, B>,
    {
        let elem = elem.as_type();
        // Boundary: the caller's element type, admitted against this module.
        let slot = elem.slot_in(self.id())?;
        require_component(TypePosition::VectorElement, elem)?;
        Ok(VectorType::new(
            self.core.ctx.scalable_vector_type(slot, min_lanes),
            self,
        ))
    }

    /// Literal struct type, packed or not.
    pub(super) fn literal_struct_type<I, T>(
        self,
        elements: I,
        packed: bool,
    ) -> IrResult<StructType<'ctx, StructBodyDyn, B, C>>
    where
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
    {
        let elems = struct_element_slots(self.id(), elements)?;
        Ok(StructType::new(
            self.core.ctx.literal_struct_type(elems, packed),
            self,
        ))
    }

    /// Function type, variadic or not.
    ///
    /// Mirrors `FunctionType::FunctionType` (`lib/IR/Type.cpp`): the result is
    /// checked first (`isValidReturnType`), then each parameter in order
    /// (`isValidArgumentType`). Upstream `assert`s both; here each is
    /// [`IrError::InvalidTypeComponent`], after the component's module check
    /// ([`IrError::ForeignType`]).
    pub(super) fn raw_function_type<I, R, T>(
        self,
        return_type: R,
        parameters: I,
        is_var_arg: bool,
    ) -> IrResult<FunctionType<'ctx, B, C>>
    where
        I: IntoIterator<Item = T>,
        R: IrType<'ctx, B>,
        T: IrType<'ctx, B>,
    {
        let owner = self.id();
        let return_type = return_type.as_type();
        // Boundary: the caller's result type, admitted against this module.
        let ret = return_type.slot_in(owner)?;
        require_component(TypePosition::FunctionReturn, return_type)?;
        let params = parameters
            .into_iter()
            .enumerate()
            .map(|(index, parameter)| {
                let parameter = parameter.as_type();
                // Boundary: each caller parameter type, admitted against this
                // module.
                let slot = parameter.slot_in(owner)?;
                require_component(TypePosition::FunctionParameter { index }, parameter)?;
                Ok(slot)
            })
            .collect::<IrResult<Box<[TypeSlot]>>>()?;
        Ok(FunctionType::new(
            self.core.ctx.function_type(ret, params, is_var_arg)?,
            self,
        ))
    }

    /// An existing identified struct type by name, or `None`.
    pub(super) fn named_struct(self, name: &str) -> Option<StructType<'ctx, StructBodyDyn, B, C>> {
        self.core.require_coherent().ok()?;
        self.core
            .ctx
            .named_struct(name)
            .map(|id| StructType::new(id, self))
    }
}

// Identified types change module text. Even a Mutable handle needs a
// registration loan for that edit. Immutable structural interning above
// remains available to a reader.
impl<'ctx, B: ModuleBrand + 'ctx> ModuleRef<'ctx, B, Mutable> {
    /// Idempotently intern schema `S`'s named struct type; see
    /// [`TypeWriter::get_or_insert_struct_of`].
    pub(super) fn get_or_insert_struct_of<S>(
        self,
        authority: PublicationAuthority<'_, 'ctx>,
    ) -> IrResult<StructOf<'ctx, S, B>>
    where
        S: StructSchema,
    {
        let ty = self.mint_layout::<S>(authority)?;
        // The plan answered yes and the mint followed it, so `%S` has `S`'s
        // body.
        Ok(StructOf::new_unchecked(StructType::<BodySet, B>::new(
            ty.slot_trusting_same_module(),
            self,
        )))
    }

    /// Layout `L`'s type in this module. The one door into a mint: a walk that
    /// creates nothing gives the mint's answer first, so a refusal at any depth
    /// leaves the module as it was.
    pub(crate) fn mint_layout<L: FieldLayout>(
        self,
        authority: PublicationAuthority<'_, 'ctx>,
    ) -> IrResult<Type<'ctx, B>> {
        // A matching child can be held before its parent opens the edit.
        // Admit the parent's revision before permanently holding that child.
        self.mint_layout_after::<L>(authority, |registrations| {
            self.core
                .check_signature_capacity(registrations, SignatureTarget::TypeOnly)
        })
    }

    /// Apply the enclosing operation's read-only preflight before this
    /// layout defines a body or permanently holds an existing name.
    pub(super) fn mint_layout_after<L: FieldLayout>(
        self,
        authority: PublicationAuthority<'_, 'ctx>,
        preflight: impl FnOnce(u64) -> IrResult<()>,
    ) -> IrResult<Type<'ctx, B>> {
        let mut publication = crate::struct_schema::SchemaPublication::new(self, authority)?;
        let mut plan = MintPlan::new(authority);
        L::plan_mint(self.read_only(), &mut plan, CrateOnly(()))?;
        if plan.changes_schema() {
            preflight(plan.registrations())?;
        }
        let ty = L::mint_type(&mut publication)?;
        publication.complete();
        Ok(ty)
    }
}

impl<'ctx, B: ModuleBrand> crate::struct_schema::SchemaPublication<'_, 'ctx, B> {
    /// Mint schema `S`'s named struct type in this module, its body built
    /// from the field layouts: an existing `%S` with a body is taken as it is;
    /// otherwise the fields come first, then find or create `%S` and set its
    /// body.
    ///
    /// Reached only through [`ModuleRef::mint_layout`], whose plan has
    /// already answered every question this could refuse on: a body that
    /// differs ([`IrError::StructBodyMismatch`]) and a schema that contains
    /// itself by value ([`IrError::RecursiveStructBody`]), the two a
    /// `StructType::setBodyOrError` port and a name lookup would otherwise meet
    /// here. So nothing is created on a refusal, at any depth. The body setter
    /// keeps its own `checkBody` port, and its `Result` is carried rather than
    /// asserted away. `S::NAME` must not be empty —
    /// `StructType::create(Context, "")` makes an anonymous struct — which is
    /// checked at compile time.
    ///
    /// Each struct this answers for is held by its schema from here on, so
    /// [`TypeWriter::set_struct_name`] refuses it: a `StructOf` proves `%S`, a nested
    /// field's `%Point` included.
    pub(crate) fn mint_struct_of<S>(&mut self) -> IrResult<TypeSlot>
    where
        S: StructSchema,
    {
        const {
            assert!(
                !S::NAME.is_empty(),
                "a struct schema's NAME must not be empty"
            )
        };
        let context = self.module().context();
        if let Some(id) = context.named_struct(S::NAME) {
            let has_body = context
                .type_data(id)
                .as_struct()
                .unwrap_or_else(|| unreachable!("named struct id stores struct data"))
                .body
                .borrow()
                .is_some();
            if has_body {
                self.check_existing()?;
                context.hold_schema_struct(id);
                return Ok(id);
            }
        }
        let field_types = <S::Fields as FieldList>::mint_types(self)?;
        // Internal: each field type was minted in this module by its layout.
        let elements: Box<[TypeSlot]> = field_types
            .iter()
            .map(|t| t.slot_trusting_same_module())
            .collect();
        let edit = self.writing()?;
        let id = context
            .named_struct(S::NAME)
            .unwrap_or_else(|| context.create_named_struct(edit, S::NAME));
        context
            .prepare_struct_body(
                id,
                StructBody {
                    elements,
                    packed: S::PACKED,
                },
            )?
            .publish(edit);
        context.hold_schema_struct(id);
        Ok(id)
    }
}

impl<'ctx, B: ModuleBrand> From<&'ctx ModuleCore> for ModuleRef<'ctx, B, ReadOnly> {
    #[inline]
    fn from(core: &'ctx ModuleCore) -> Self {
        ModuleRef::new(core)
    }
}

/// A module's reference carries the capability its state grants: `Mutable` for
/// an unverified module, `ReadOnly` for a verified one (D8).
impl<'ctx, B: ModuleBrand + 'ctx, S: ModuleState> From<&'ctx Module<B, S>>
    for ModuleRef<'ctx, B, S::Capability>
{
    #[inline]
    fn from(module: &'ctx Module<B, S>) -> Self {
        module.capability_ref()
    }
}

impl<B: ModuleBrand, C: Capability> PartialEq for ModuleRef<'_, B, C> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.core.id == other.core.id
    }
}
impl<B: ModuleBrand, C: Capability> Eq for ModuleRef<'_, B, C> {}
impl<B: ModuleBrand, C: Capability> Hash for ModuleRef<'_, B, C> {
    #[inline]
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.core.id.hash(h);
    }
}
impl<B: ModuleBrand, C: Capability> core::fmt::Debug for ModuleRef<'_, B, C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("ModuleRef").field(&self.core.id).finish()
    }
}

// --------------------------------------------------------------------------
// ModuleView helper
// --------------------------------------------------------------------------

/// Branded view of a module: everything reachable without mutation authority.
///
/// `ModuleView` lets handles report their owning module without exposing the
/// crate-private storage or the linear verification-state token. Beyond reads
/// it carries the full type-constructor surface (see the `Type constructors`
/// section below for why that is not a loosening). A [`StructSchema`]'s named
/// struct is the exception: creating it or setting its body changes what the
/// module prints, so that takes
/// [`TypeWriter::get_or_insert_struct_of`] on an unverified module (D8).
///
/// This is the **read capability** grade over a module's storage;
/// [`ModuleRef`] is the bare **storage pointer** grade. The two have the same
/// layout on purpose — see [`ModuleRef`]'s "Why this is not `ModuleView`"
/// section for why they stay distinct types.
#[derive(Branded)]
#[branded(Clone, Copy)]
pub struct ModuleView<'ctx, B: ModuleBrand> {
    core: &'ctx ModuleCore,
    _brand: Invariant<B>,
}

/// Read-only branded view of a global variable.
#[derive(Branded)]
pub struct GlobalVariableView<'ctx, B: ModuleBrand> {
    global: GlobalVariable<'ctx, B, ReadOnly>,
}

impl<'ctx, B: ModuleBrand + 'ctx> GlobalVariableView<'ctx, B> {
    #[inline]
    pub(super) fn new(global: GlobalVariable<'ctx, B, ReadOnly>) -> Self {
        Self { global }
    }

    #[inline]
    pub fn module(self) -> ModuleView<'ctx, B> {
        self.global.module()
    }

    #[inline]
    pub fn ty(self) -> PointerType<'ctx, crate::SpaceDyn, B, ReadOnly> {
        self.global.ty()
    }

    #[inline]
    pub fn value_type(self) -> Type<'ctx, B, ReadOnly> {
        self.global.value_type()
    }

    #[inline]
    pub fn address_space(self) -> AddressSpace {
        self.global.address_space()
    }

    #[inline]
    pub fn name(self) -> Option<String> {
        self.global.name()
    }

    #[inline]
    pub fn is_constant(self) -> bool {
        self.global.is_constant()
    }

    #[inline]
    pub fn is_externally_initialized(self) -> bool {
        self.global.is_externally_initialized()
    }

    /// Check the current initializer on the owning module.
    #[inline]
    pub fn has_initializer(self) -> IrResult<bool> {
        self.global.has_initializer()
    }

    /// Recheck the owner before reading the current initializer, including
    /// for a view obtained from an earlier snapshot.
    #[inline]
    pub fn initializer(self) -> IrResult<Option<Constant<'ctx, B, ReadOnly>>> {
        self.global.initializer()
    }

    #[inline]
    pub fn linkage(self) -> Linkage {
        self.global.linkage()
    }

    #[inline]
    pub fn visibility(self) -> Visibility {
        self.global.visibility()
    }

    #[inline]
    pub fn dll_storage_class(self) -> DllStorageClass {
        self.global.dll_storage_class()
    }

    #[inline]
    pub fn thread_local_mode(self) -> ThreadLocalMode {
        self.global.thread_local_mode()
    }

    #[inline]
    pub fn unnamed_addr(self) -> UnnamedAddr {
        self.global.unnamed_addr()
    }

    #[inline]
    pub fn align(self) -> MaybeAlign {
        self.global.align()
    }

    #[inline]
    pub fn has_section(self) -> bool {
        self.global.has_section()
    }

    #[inline]
    pub fn section(self) -> Option<String> {
        self.global.section()
    }

    #[inline]
    pub fn partition(self) -> Option<String> {
        self.global.partition()
    }

    #[inline]
    pub fn comdat(self) -> Option<ComdatView<'ctx, B>> {
        self.global.comdat().map(ComdatView::new)
    }

    #[inline]
    pub fn metadata(self) -> IrResult<MetadataAttachmentSet<B>> {
        self.global.metadata()
    }
}

/// Read-only branded view of a global alias.
#[derive(Branded)]
pub struct GlobalAliasView<'ctx, B: ModuleBrand> {
    alias: GlobalAlias<'ctx, B, ReadOnly>,
}

impl<'ctx, B: ModuleBrand + 'ctx> GlobalAliasView<'ctx, B> {
    #[inline]
    pub(super) fn new(alias: GlobalAlias<'ctx, B, ReadOnly>) -> Self {
        Self { alias }
    }

    #[inline]
    pub fn module(self) -> ModuleView<'ctx, B> {
        self.alias.module()
    }

    #[inline]
    pub fn ty(self) -> PointerType<'ctx, crate::SpaceDyn, B, ReadOnly> {
        self.alias.ty()
    }

    #[inline]
    pub fn value_type(self) -> Type<'ctx, B, ReadOnly> {
        self.alias.value_type()
    }

    #[inline]
    pub fn address_space(self) -> AddressSpace {
        self.alias.address_space()
    }

    #[inline]
    pub fn name(self) -> Option<String> {
        self.alias.name()
    }

    /// Check the owner again before reading the alias's current target.
    #[inline]
    pub fn aliasee(self) -> IrResult<Constant<'ctx, B, ReadOnly>> {
        self.alias.aliasee()
    }

    #[inline]
    pub fn linkage(self) -> Linkage {
        self.alias.linkage()
    }

    #[inline]
    pub fn visibility(self) -> Visibility {
        self.alias.visibility()
    }

    #[inline]
    pub fn dll_storage_class(self) -> DllStorageClass {
        self.alias.dll_storage_class()
    }

    #[inline]
    pub fn thread_local_mode(self) -> ThreadLocalMode {
        self.alias.thread_local_mode()
    }

    #[inline]
    pub fn unnamed_addr(self) -> UnnamedAddr {
        self.alias.unnamed_addr()
    }

    #[inline]
    pub fn metadata(self) -> IrResult<MetadataAttachmentSet<B>> {
        self.alias.metadata()
    }

    #[inline]
    pub fn partition(self) -> Option<String> {
        self.alias.partition()
    }
}

/// Read-only branded view of a global ifunc.
#[derive(Branded)]
pub struct GlobalIfuncView<'ctx, B: ModuleBrand> {
    ifunc: GlobalIfunc<'ctx, B, ReadOnly>,
}

impl<'ctx, B: ModuleBrand + 'ctx> GlobalIfuncView<'ctx, B> {
    #[inline]
    pub(super) fn new(ifunc: GlobalIfunc<'ctx, B, ReadOnly>) -> Self {
        Self { ifunc }
    }

    #[inline]
    pub fn module(self) -> ModuleView<'ctx, B> {
        self.ifunc.module()
    }

    #[inline]
    pub fn ty(self) -> PointerType<'ctx, crate::SpaceDyn, B, ReadOnly> {
        self.ifunc.ty()
    }

    #[inline]
    pub fn value_type(self) -> Type<'ctx, B, ReadOnly> {
        self.ifunc.value_type()
    }

    #[inline]
    pub fn address_space(self) -> AddressSpace {
        self.ifunc.address_space()
    }

    #[inline]
    pub fn name(self) -> Option<String> {
        self.ifunc.name()
    }

    /// Check the owner again before reading the ifunc's current resolver.
    #[inline]
    pub fn resolver(self) -> IrResult<Constant<'ctx, B, ReadOnly>> {
        self.ifunc.resolver()
    }

    #[inline]
    pub fn linkage(self) -> Linkage {
        self.ifunc.linkage()
    }

    #[inline]
    pub fn visibility(self) -> Visibility {
        self.ifunc.visibility()
    }

    #[inline]
    pub fn metadata(self) -> IrResult<MetadataAttachmentSet<B>> {
        self.ifunc.metadata()
    }

    #[inline]
    pub fn partition(self) -> Option<String> {
        self.ifunc.partition()
    }
}

/// Read-only branded view of a COMDAT.
#[derive(Branded)]
pub struct ComdatView<'ctx, B: ModuleBrand> {
    comdat: ComdatRef<'ctx, B, ReadOnly>,
}

impl<'ctx, B: ModuleBrand + 'ctx> ComdatView<'ctx, B> {
    #[inline]
    pub(super) fn new(comdat: ComdatRef<'ctx, B, ReadOnly>) -> Self {
        Self { comdat }
    }

    #[inline]
    pub fn module(self) -> ModuleView<'ctx, B> {
        ModuleView::new(self.comdat.module.module())
    }

    #[inline]
    pub fn name(self) -> &'ctx str {
        self.comdat.name()
    }

    #[inline]
    pub fn selection_kind(self) -> SelectionKind {
        self.comdat.selection_kind()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> ModuleView<'ctx, B> {
    /// Look up a module-level named metadata node. The raw table also
    /// serves internal publication, but a new public ID requires coherence.
    pub fn named_metadata(self, name: &NamedMetadataName) -> Option<NamedMetadataId<B>> {
        self.core.require_coherent().ok()?;
        self.core
            .named_metadata(name)
            .map(NamedMetadataId::from_stored)
    }

    #[inline]
    pub(super) fn new(core: &'ctx ModuleCore) -> Self {
        Self {
            core,
            _brand: PhantomData,
        }
    }

    fn discard_verification(self) {
        self.core.revision_observed.set(true);
        if matches!(
            self.core.verification_state.get(),
            PassVerification::Current(_)
        ) {
            self.core.verification_state.set(PassVerification::Required);
        }
    }

    pub(crate) fn verify_for_pass(self) -> IrResult<()> {
        self.core.require_coherent()?;
        // The driver starts with verified IR and discards this witness when
        // an edit phase can change it. Public unverify also discards it.
        match self.core.verification_state.get() {
            PassVerification::Current(user) if user == self.context().last_constant_user() => {}
            PassVerification::Current(_) | PassVerification::Required => {
                verify_module(self.core)?;
                self.restore_verified_for_pass();
            }
            PassVerification::Interrupted => return Err(IrError::MutationInterrupted),
        }
        Ok(())
    }

    pub(crate) fn verified_for_pass(self) -> bool {
        self.core.require_coherent().is_ok()
            && self.core.verification_state.get()
                == PassVerification::Current(self.context().last_constant_user())
    }

    fn restore_verified_for_pass(self) {
        if self.core.verification_state.get() != PassVerification::Interrupted {
            self.core.verification_state.set(PassVerification::Current(
                self.context().last_constant_user(),
            ));
        }
    }

    #[inline]
    pub(crate) fn analysis_revision(self) -> AnalysisRevision {
        // A later publication must not reuse a key that may now name a
        // cached result, even if the same writer remains active.
        self.core.revision_observed.set(true);
        self.current_revision()
    }

    /// Comparing a retained premise does not acquire a new analysis.
    /// Even a stale match must leave an unfenced writer's revision reusable.
    pub(super) fn matches_analysis_revision(self, revision: AnalysisRevision) -> bool {
        self.current_revision() == revision
    }

    fn current_revision(self) -> AnalysisRevision {
        AnalysisRevision {
            verification: self.core.verification_generation,
            edit: self.core.edit_revision.get(),
            constant_uses: self.context().last_constant_user(),
        }
    }

    #[inline]
    pub(super) fn core_ref(self) -> &'ctx ModuleCore {
        self.core
    }

    #[inline]
    pub(super) fn context(self) -> &'ctx Context {
        self.core.context()
    }

    /// Owning module's [`ModuleId`].
    #[inline]
    pub fn id(self) -> ModuleId {
        self.core.id()
    }

    /// Resolve a storable id back into its borrowing handle — the same
    /// module-tag choke point as [`Module::resolve`], reachable from a read-only
    /// [`ModuleView`].
    ///
    /// This is what lets a *pass* speak ids: the capability-graded pass surface
    /// hands out a `ModuleView` (never `&Module`, whose declaration surface no
    /// mutating rung's preservation floor accounts for), so without this the
    /// ids a pass stores would have no resolution path inside `run`.
    ///
    /// An owner mismatch, erased slot or interrupted write is an error. Success
    /// establishes a live identity in this owner. An instruction may still
    /// be detached or unavailable at a particular insertion point.
    #[inline]
    pub fn resolve<I>(self, id: I) -> IrResult<I::View<ReadOnly>>
    where
        I: ViewIn<'ctx, B>,
    {
        id.resolve_checked(self.read_only_ref())
    }

    /// A presence-only lookup. Use [`resolve`](Self::resolve) for admission errors.
    #[inline]
    pub fn try_view<I>(self, id: I) -> Option<I::View<ReadOnly>>
    where
        I: ViewIn<'ctx, B>,
    {
        self.resolve(id).ok()
    }

    /// Crate-internal: this view's module reference at the read grade.
    #[inline]
    fn read_only_ref(self) -> ModuleRef<'ctx, B, ReadOnly> {
        ModuleRef::new(self.core)
    }

    /// Whether the `"SemanticInterposition"` module flag is set. Mirrors
    /// `Module::getSemanticInterposition`.
    #[inline]
    pub fn semantic_interposition(self) -> bool {
        self.core.semantic_interposition()
    }

    /// Module identifier.
    #[inline]
    pub fn name(self) -> &'ctx str {
        self.core.name()
    }

    /// `source_filename = "..."` directive.
    #[inline]
    pub fn source_filename(self) -> Option<std::sync::Arc<str>> {
        self.core.source_filename()
    }

    /// Immutable snapshot of the installed layout. It shares the struct-layout
    /// cache and remains valid after a writer replaces the module's layout.
    #[inline]
    pub fn data_layout(self) -> std::sync::Arc<DataLayout> {
        self.core.data_layout_shared()
    }

    /// Target triple directive.
    #[inline]
    pub fn target_triple(self) -> Option<String> {
        self.core.target_triple()
    }

    /// Module-level inline assembly.
    #[inline]
    pub fn module_asm(self) -> String {
        self.core.module_asm()
    }

    #[inline]
    pub(super) fn metadata_store(self) -> core::cell::Ref<'ctx, MetadataStore> {
        self.core.metadata_store()
    }

    // ---- Type constructors ----
    //
    // Constructing a type is preservation-**neutral**: it interns into the
    // context's type table and touches no function, block, or global, so it can
    // invalidate no analysis. That is why the read-only view carries the same
    // constructor set as the [`Module<Unverified>`] token — code holding only a
    // view (a pass at any capability rung, for instance) can still name the
    // types it needs. *Declarations* — [`Globals::add_global`],
    // [`Globals::add_function_dyn`], [`TypeWriter::set_struct_body`] and friends —
    // require module editing authority.

    /// `void`.
    #[inline]
    pub fn void_type(self) -> VoidType<'ctx, B, ReadOnly> {
        self.read_only_ref().void_type()
    }

    /// `label`.
    #[inline]
    pub fn label_type(self) -> LabelType<'ctx, B, ReadOnly> {
        self.read_only_ref().label_type()
    }

    /// `metadata`.
    #[inline]
    pub fn metadata_type(self) -> MetadataType<'ctx, B, ReadOnly> {
        self.read_only_ref().metadata_type()
    }

    /// `token`.
    #[inline]
    pub fn token_type(self) -> TokenType<'ctx, B, ReadOnly> {
        self.read_only_ref().token_type()
    }

    /// `half`.
    #[inline]
    pub fn half_type(self) -> FloatType<'ctx, Half, B, ReadOnly> {
        self.read_only_ref().half_type()
    }

    /// `bfloat`.
    #[inline]
    pub fn bfloat_type(self) -> FloatType<'ctx, Bfloat, B, ReadOnly> {
        self.read_only_ref().bfloat_type()
    }

    /// `float` (32-bit IEEE 754).
    #[inline]
    pub fn f32_type(self) -> FloatType<'ctx, f32, B, ReadOnly> {
        self.read_only_ref().f32_type()
    }

    /// `double` (64-bit IEEE 754).
    #[inline]
    pub fn f64_type(self) -> FloatType<'ctx, f64, B, ReadOnly> {
        self.read_only_ref().f64_type()
    }

    /// `fp128`.
    #[inline]
    pub fn fp128_type(self) -> FloatType<'ctx, Fp128, B, ReadOnly> {
        self.read_only_ref().fp128_type()
    }

    /// `x86_fp80`.
    #[inline]
    pub fn x86_fp80_type(self) -> FloatType<'ctx, X86Fp80, B, ReadOnly> {
        self.read_only_ref().x86_fp80_type()
    }

    /// `ppc_fp128`.
    #[inline]
    pub fn ppc_fp128_type(self) -> FloatType<'ctx, PpcFp128, B, ReadOnly> {
        self.read_only_ref().ppc_fp128_type()
    }

    /// `x86_amx`.
    #[inline]
    pub fn x86_amx_type(self) -> Type<'ctx, B, ReadOnly> {
        self.read_only_ref().x86_amx_type()
    }

    /// `exnref`.
    #[inline]
    pub fn wasm_exnref_type(self) -> Type<'ctx, B, ReadOnly> {
        self.read_only_ref().wasm_exnref_type()
    }

    /// `i1`.
    #[inline]
    pub fn bool_type(self) -> IntType<'ctx, bool, B, ReadOnly> {
        self.read_only_ref().bool_type()
    }

    /// Alias for [`Self::bool_type`].
    #[inline]
    pub fn i1_type(self) -> IntType<'ctx, bool, B, ReadOnly> {
        self.bool_type()
    }

    /// `i8`.
    #[inline]
    pub fn i8_type(self) -> IntType<'ctx, i8, B, ReadOnly> {
        self.read_only_ref().i8_type()
    }

    /// `i16`.
    #[inline]
    pub fn i16_type(self) -> IntType<'ctx, i16, B, ReadOnly> {
        self.read_only_ref().i16_type()
    }

    /// `i32`.
    #[inline]
    pub fn i32_type(self) -> IntType<'ctx, i32, B, ReadOnly> {
        self.read_only_ref().i32_type()
    }

    /// `i64`.
    #[inline]
    pub fn i64_type(self) -> IntType<'ctx, i64, B, ReadOnly> {
        self.read_only_ref().i64_type()
    }

    /// `i128`.
    #[inline]
    pub fn i128_type(self) -> IntType<'ctx, i128, B, ReadOnly> {
        self.read_only_ref().i128_type()
    }

    /// Run-time-width integer type. Errors when `bits` falls outside
    /// `MIN_INT_BITS..=MAX_INT_BITS`.
    #[inline]
    pub fn custom_width_int_type(self, bits: u32) -> IrResult<IntType<'ctx, IntDyn, B, ReadOnly>> {
        self.read_only_ref().custom_width_int_type(bits)
    }

    /// Const-generic integer type. Const-evaluated range check at
    /// monomorphisation: `N` outside `MIN_INT_BITS..=MAX_INT_BITS` is a
    /// compile error.
    #[inline]
    pub fn int_type_n<const N: u32>(self) -> IntType<'ctx, Width<N>, B, ReadOnly> {
        self.read_only_ref().int_type_n::<N>()
    }

    /// Opaque pointer in address space `addr_space` (`0` = default). The space
    /// is a run-time number, so the type is marked [`SpaceDyn`](crate::SpaceDyn);
    /// [`ptr_type_in`](Self::ptr_type_in) names a static one.
    #[inline]
    pub fn ptr_type(
        self,
        addr_space: AddressSpace,
    ) -> PointerType<'ctx, crate::SpaceDyn, B, ReadOnly> {
        self.read_only_ref().ptr_type(addr_space)
    }

    /// Opaque pointer in address space `N`, marked [`Space<N>`](crate::Space).
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// assert_eq!(m.as_view().ptr_type_in::<3>().to_string(), "ptr addrspace(3)");
    /// ```
    #[inline]
    pub fn ptr_type_in<const N: u32>(self) -> PointerType<'ctx, crate::Space<N>, B, ReadOnly> {
        self.read_only_ref().ptr_type_in::<N>()
    }

    /// Typed pointer `typedptr(<pointee>, <addrspace>)` — an analysis-only
    /// type, which no IR type contains (`TypedPointerType.h`). For a typed
    /// pointee, [`TypedPointerType::of`] cannot fail.
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidTypeComponent`] for a pointee
    /// `TypedPointerType::isValidElementType` refuses (`void`, `label`,
    /// `metadata`, `token`, `x86_amx`); [`IrError::ForeignType`] for one of
    /// another module, checked first.
    ///
    /// ```
    /// # use llvmkit_ir::{AddressSpace, Module};
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// let space = AddressSpace::DEFAULT;
    /// assert_eq!(view.typed_pointer_type(view.i32_type(), space)?.to_string(), "typedptr(i32, 0)");
    /// assert!(view.typed_pointer_type(view.void_type(), space).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    #[inline]
    pub fn typed_pointer_type<T>(
        self,
        pointee: T,
        addr_space: AddressSpace,
    ) -> IrResult<TypedPointerType<'ctx, B, ReadOnly>>
    where
        T: IrType<'ctx, B>,
    {
        self.read_only_ref().typed_pointer_type(pointee, addr_space)
    }

    /// `[len x elem]` array, checked. Mirrors `ArrayType::get`.
    ///
    /// Refuses an `elem` from another module ([`IrError::ForeignType`]) and
    /// one `ArrayType::isValidElementType` rejects — `void`, `label`,
    /// `metadata`, a function type, `token` or `x86_amx`
    /// ([`IrError::InvalidTypeComponent`]). A zero `len` is allowed, as in
    /// LLVM. For a typed handle, [`ArrayType::of`] is the route that cannot
    /// fail.
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// assert!(view.array_type(view.label_type(), 2).is_err()); // [2 x label]
    /// assert!(view.array_type(view.i32_type(), 2).is_ok());
    /// ```
    #[inline]
    pub fn array_type<T>(
        self,
        elem: T,
        len: u64,
    ) -> IrResult<ArrayType<'ctx, ElemDyn, ArrLenDyn, B, ReadOnly>>
    where
        T: IrType<'ctx, B>,
    {
        self.read_only_ref().array_type(elem, len)
    }

    /// Const-generic typed array `[N x E]`. The element marker `E` projects
    /// the scalar element type and `N` pins the element count. Unlike
    /// [`vector_type_n`](Self::vector_type_n), `N == 0` is **not** rejected:
    /// LLVM permits zero-length arrays `[0 x T]`.
    #[inline]
    pub fn array_type_n<E, const N: usize>(self) -> ArrayType<'ctx, E, ArrLen<N>, B, ReadOnly>
    where
        E: StaticVecElem<'ctx, B>,
    {
        self.read_only_ref().array_type_n::<E, N>()
    }

    /// Fixed `<lanes x elem>` vector, checked. Mirrors `FixedVectorType::get`.
    ///
    /// Refuses an `elem` from another module ([`IrError::ForeignType`]) and
    /// one `VectorType::isValidElementType` rejects — anything but an
    /// integer, a float, a pointer, or a target type that declares
    /// `CanBeVectorElement` ([`IrError::InvalidTypeComponent`]). A zero lane
    /// count is unspellable: `lanes` is a [`NonZeroU32`]. For a typed
    /// integer, float or pointer handle, [`VectorType::of`] is the route that
    /// cannot fail.
    ///
    /// ```
    /// # use llvmkit_ir::{Module, lanes};
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// let array = view.array_type_n::<i32, 2>();
    /// assert!(view.vector_type(array, lanes::<4>()).is_err()); // <4 x [2 x i32]>
    /// assert!(view.vector_type(view.i32_type(), lanes::<4>()).is_ok());
    /// ```
    #[inline]
    pub fn vector_type<T>(
        self,
        elem: T,
        lanes: NonZeroU32,
    ) -> IrResult<VectorType<'ctx, ElemDyn, LenDyn, B, ReadOnly>>
    where
        T: IrType<'ctx, B>,
    {
        self.read_only_ref().vector_type(elem, lanes)
    }

    /// Scalable `<vscale x min_lanes x elem>` vector, checked. Mirrors
    /// `ScalableVectorType::get`.
    ///
    /// Refuses what [`Self::vector_type`] refuses, for the same reasons;
    /// [`VectorType::scalable_of`] is the route that cannot fail.
    ///
    /// ```
    /// # use llvmkit_ir::{Module, lanes};
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// assert!(view.scalable_vector_type(view.void_type(), lanes::<4>()).is_err());
    /// assert!(view.scalable_vector_type(view.f32_type(), lanes::<4>()).is_ok());
    /// ```
    #[inline]
    pub fn scalable_vector_type<T>(
        self,
        elem: T,
        min_lanes: NonZeroU32,
    ) -> IrResult<VectorType<'ctx, ElemDyn, LenDyn, B, ReadOnly>>
    where
        T: IrType<'ctx, B>,
    {
        self.read_only_ref().scalable_vector_type(elem, min_lanes)
    }

    /// Const-generic typed vector `<N x E>`. The element marker `E` projects
    /// the scalar element type and `N` pins the lane count.
    /// `const`-evaluated at monomorphisation: `N == 0` is a compile error.
    #[inline]
    pub fn vector_type_n<E, const N: u32>(self) -> VectorType<'ctx, E, Len<N>, B, ReadOnly>
    where
        E: StaticVecElem<'ctx, B>,
    {
        self.read_only_ref().vector_type_n::<E, N>()
    }

    /// Literal (unnamed) struct type `{ .. }`.
    ///
    /// # Errors
    ///
    /// Refuses an element that cannot live in a struct — `void`, `label`,
    /// `metadata`, a function type or `token` — with
    /// [`IrError::InvalidTypeComponent`], and a type from another module with
    /// [`IrError::ForeignType`].
    ///
    /// **Stricter than LLVM's C++ API.** `StructType::get` accepts those
    /// elements; `LLParser::parseStructBody` rejects them (`invalid element
    /// type for struct`), so a module built that way prints text no parser —
    /// llvmkit's or LLVM's — reads back. `Verifier.cpp`'s header states the
    /// rule ("It should be illegal to put a label into any other type (like a
    /// structure)"), and MLIR's `LLVMStructType::verifyInvariants` enforces it at
    /// construction; llvmkit does the same. See `docs/divergences.md`.
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// assert!(view.struct_type([view.label_type()]).is_err());
    /// assert!(view.struct_type([view.i32_type()]).is_ok());
    /// ```
    #[inline]
    pub fn struct_type<I, T>(
        self,
        elements: I,
    ) -> IrResult<StructType<'ctx, StructBodyDyn, B, ReadOnly>>
    where
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
    {
        self.read_only_ref().literal_struct_type(elements, false)
    }

    /// Packed literal struct type `<{ .. }>`.
    ///
    /// # Errors
    ///
    /// Refuses an element that cannot live in a struct — `void`, `label`,
    /// `metadata`, a function type or `token` — with
    /// [`IrError::InvalidTypeComponent`], and a type from another module with
    /// [`IrError::ForeignType`].
    ///
    /// **Stricter than LLVM's C++ API.** `StructType::get` accepts those
    /// elements; `LLParser::parseStructBody` rejects them (`invalid element
    /// type for struct`), so a module built that way prints text no parser —
    /// llvmkit's or LLVM's — reads back. `Verifier.cpp`'s header states the
    /// rule ("It should be illegal to put a label into any other type (like a
    /// structure)"), and MLIR's `LLVMStructType::verifyInvariants` enforces it at
    /// construction; llvmkit does the same. See `docs/divergences.md`.
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// assert!(view.packed_struct_type([view.label_type()]).is_err());
    /// assert!(view.packed_struct_type([view.i32_type()]).is_ok());
    /// ```
    #[inline]
    pub fn packed_struct_type<I, T>(
        self,
        elements: I,
    ) -> IrResult<StructType<'ctx, StructBodyDyn, B, ReadOnly>>
    where
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
    {
        self.read_only_ref().literal_struct_type(elements, true)
    }

    /// Function type `ret (params...)`.
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidTypeComponent`] for a result
    /// `FunctionType::isValidReturnType` refuses (a function, `label` or
    /// `metadata`) or a parameter `isValidArgumentType` refuses (not first
    /// class, or `label`), the result checked first; [`IrError::ForeignType`]
    /// for a component of another module, checked before its kind.
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// let ty = view.function_type(view.i32_type(), [view.i64_type()])?;
    /// assert_eq!(ty.to_string(), "i32 (i64)");
    /// assert!(view.function_type(view.void_type(), [view.label_type()]).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    #[inline]
    pub fn function_type<I, R, T>(
        self,
        return_type: R,
        parameters: I,
    ) -> IrResult<FunctionType<'ctx, B, ReadOnly>>
    where
        I: IntoIterator<Item = T>,
        R: IrType<'ctx, B>,
        T: IrType<'ctx, B>,
    {
        self.read_only_ref()
            .raw_function_type(return_type, parameters, false)
    }

    /// Variadic function type `ret (params..., ...)`.
    ///
    /// # Errors
    ///
    /// As [`function_type`](Self::function_type).
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// let ty = view.variadic_function_type(view.i32_type(), [view.ptr_type_in::<0>()])?;
    /// assert_eq!(ty.to_string(), "i32 (ptr, ...)");
    /// assert!(view.variadic_function_type(view.label_type(), [view.ptr_type_in::<0>()]).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    #[inline]
    pub fn variadic_function_type<I, R, T>(
        self,
        return_type: R,
        parameters: I,
    ) -> IrResult<FunctionType<'ctx, B, ReadOnly>>
    where
        I: IntoIterator<Item = T>,
        R: IrType<'ctx, B>,
        T: IrType<'ctx, B>,
    {
        self.read_only_ref()
            .raw_function_type(return_type, parameters, true)
    }

    /// A function type with no parameters. Avoids the empty-iterator
    /// inference cliff of [`function_type`](Self::function_type): with an
    /// empty iterator the element type `T` cannot be inferred, so callers
    /// otherwise have to spell it. This pins the element type for them —
    /// `function_type_no_parameters(ret)` is exactly
    /// `function_type(ret, [] as [Type; 0])`.
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidTypeComponent`] for a result
    /// `FunctionType::isValidReturnType` refuses, [`IrError::ForeignType`] for
    /// one of another module.
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// assert_eq!(view.function_type_no_parameters(view.void_type())?.to_string(), "void ()");
    /// assert!(view.function_type_no_parameters(view.metadata_type()).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    #[inline]
    pub fn function_type_no_parameters<R>(
        self,
        return_type: R,
    ) -> IrResult<FunctionType<'ctx, B, ReadOnly>>
    where
        R: IrType<'ctx, B>,
    {
        self.read_only_ref().raw_function_type(
            return_type,
            core::iter::empty::<Type<'ctx, B>>(),
            false,
        )
    }

    /// Variadic sibling of
    /// [`function_type_no_parameters`](Self::function_type_no_parameters):
    /// `ret (...)`.
    ///
    /// # Errors
    ///
    /// As [`function_type_no_parameters`](Self::function_type_no_parameters).
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// let ty = view.variadic_function_type_no_parameters(view.i32_type())?;
    /// assert_eq!(ty.to_string(), "i32 (...)");
    /// assert!(view.variadic_function_type_no_parameters(view.label_type()).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    #[inline]
    pub fn variadic_function_type_no_parameters<R>(
        self,
        return_type: R,
    ) -> IrResult<FunctionType<'ctx, B, ReadOnly>>
    where
        R: IrType<'ctx, B>,
    {
        self.read_only_ref().raw_function_type(
            return_type,
            core::iter::empty::<Type<'ctx, B>>(),
            true,
        )
    }

    /// Look up an existing identified struct by name. A missing entry or
    /// interrupted index yields [`None`].
    #[inline]
    pub fn named_struct(self, name: &str) -> Option<StructType<'ctx, StructBodyDyn, B, ReadOnly>> {
        self.read_only_ref().named_struct(name)
    }

    /// Target extension type `target("name", type_params..., int_params...)`.
    ///
    /// # Errors
    ///
    /// [`IrError::TargetExtTypeParameters`] for parameter counts
    /// `TargetExtType::checkParams` refuses (`aarch64.svcount` takes none,
    /// `riscv.vector.tuple` one of each, `amdgcn.named.barrier` one integer),
    /// with upstream's message; [`IrError::ForeignType`] for a type parameter
    /// of another module, checked first.
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let view = m.as_view();
    /// let ty = view.target_ext_type("spirv.Image", [view.i32_type()], [0])?;
    /// assert_eq!(ty.to_string(), "target(\"spirv.Image\", i32, 0)");
    /// assert!(view.target_ext_type("aarch64.svcount", [view.i32_type()], []).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    #[inline]
    pub fn target_ext_type<Name, I, T, J>(
        self,
        name: Name,
        type_params: I,
        int_params: J,
    ) -> IrResult<TargetExtType<'ctx, B, ReadOnly>>
    where
        Name: Into<String>,
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
        J: IntoIterator<Item = u32>,
    {
        self.read_only_ref()
            .target_ext_type(name, type_params, int_params)
    }

    /// Snapshot functions in declaration order. Earlier snapshots retain
    /// their membership across later edits.
    ///
    /// # Errors
    /// Returns [`IrError::MutationInterrupted`] after a partial write.
    #[inline]
    pub fn functions(
        self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = FunctionView<'ctx, B>>
        + DoubleEndedIterator
        + FusedIterator
        + 'ctx,
    > {
        self.core.require_coherent()?;
        Ok(self.core.iter_functions::<B>().map(FunctionView::new))
    }

    /// Snapshot global membership in declaration order. An interrupted
    /// owner returns [`IrError::MutationInterrupted`]. Earlier snapshots
    /// retain their membership. Initializers are read from the live module.
    #[inline]
    pub fn globals(
        self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = GlobalVariableView<'ctx, B>>
        + DoubleEndedIterator
        + FusedIterator
        + 'ctx,
    > {
        Ok(self
            .read_only_ref()
            .checked_globals()?
            .map(GlobalVariableView::new))
    }

    /// Snapshot aliases in declaration order. An interrupted owner returns
    /// [`IrError::MutationInterrupted`]. Earlier snapshots retain their
    /// membership, but each aliasee is read from the live module.
    #[inline]
    pub fn aliases(
        self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = GlobalAliasView<'ctx, B>>
        + DoubleEndedIterator
        + FusedIterator
        + 'ctx,
    > {
        self.core.require_coherent()?;
        Ok(self.core.iter_aliases::<B>().map(GlobalAliasView::new))
    }

    /// Snapshot ifuncs in declaration order. An interrupted owner returns
    /// [`IrError::MutationInterrupted`]. Earlier snapshots retain their
    /// membership, but each resolver is read from the live module.
    #[inline]
    pub fn ifuncs(
        self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = GlobalIfuncView<'ctx, B>>
        + DoubleEndedIterator
        + FusedIterator
        + 'ctx,
    > {
        self.core.require_coherent()?;
        Ok(self.core.iter_ifuncs::<B>().map(GlobalIfuncView::new))
    }

    /// Snapshot this module's COMDATs in insertion order. Refuses an
    /// interrupted owner before capturing fresh membership.
    #[inline]
    pub fn comdats(
        self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = ComdatView<'ctx, B>> + DoubleEndedIterator + FusedIterator + 'ctx,
    > {
        self.core.require_coherent()?;
        Ok(self.core.stored_comdats::<B>().map(ComdatView::new))
    }
}

impl<'ctx, B: ModuleBrand> From<ModuleView<'ctx, B>> for ModuleRef<'ctx, B, ReadOnly> {
    #[inline]
    fn from(view: ModuleView<'ctx, B>) -> Self {
        ModuleRef::new(view.core)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, S> From<&'ctx Module<B, S>> for ModuleView<'ctx, B> {
    #[inline]
    fn from(module: &'ctx Module<B, S>) -> Self {
        module.as_view()
    }
}

impl<B: ModuleBrand> PartialEq for ModuleView<'_, B> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.core.id == other.core.id
    }
}

impl<B: ModuleBrand> Eq for ModuleView<'_, B> {}

impl<B: ModuleBrand> Hash for ModuleView<'_, B> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.core.id.hash(state);
    }
}

impl<B: ModuleBrand> core::fmt::Debug for ModuleView<'_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ModuleView")
            .field("id", &self.core.id)
            .field("name", &self.core.name)
            .finish()
    }
}

impl<B: ModuleBrand> core::fmt::Display for ModuleView<'_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        crate::asm_writer::fmt_module(f, self.core)
    }
}

// --------------------------------------------------------------------------
// Module
// --------------------------------------------------------------------------

/// Generation of freshly verified IR within one module identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct VerificationGeneration(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AnalysisRevision {
    verification: VerificationGeneration,
    edit: u64,
    constant_uses: Option<ValueSlot>,
}

impl AnalysisRevision {
    pub(crate) fn same_shared_state(self, other: Self) -> bool {
        self.verification == other.verification && self.constant_uses == other.constant_uses
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PassVerification {
    Required,
    // Semantic writes transition through Interrupted. Constant users can
    // change address-taken checks without spending an edit revision.
    Current(Option<ValueSlot>),
    Interrupted,
}

mod publication_authority;
pub(crate) use publication_authority::{PendingSemanticEdit, PublicationAuthority};

impl<B: ModuleBrand> LayoutToken<'_, B> {
    // Convert user-supplied strings before this boundary. Only crate-owned
    // writes to this loan's storage run with the interruption guard armed.
    fn publish_directive(
        &mut self,
        write: impl FnOnce(&PendingSemanticEdit<'_>),
    ) -> Result<(), crate::PublicationError> {
        let edit = self.publication_authority().begin_publication(None)?;
        write(&edit);
        edit.complete();
        Ok(())
    }

    /// Set the source file name, as in `Module::setSourceFileName`.
    pub fn set_source_filename(
        &mut self,
        filename: impl Into<std::sync::Arc<str>>,
    ) -> Result<(), crate::PublicationError> {
        let filename = filename.into();
        self.publish_directive(|edit| *edit.core().source_filename.write(edit) = Some(filename))
    }

    /// Omit the source file name from the module.
    pub fn clear_source_filename(&mut self) -> Result<(), crate::PublicationError> {
        self.publish_directive(|edit| *edit.core().source_filename.write(edit) = None)
    }

    /// Install a parsed layout. Mirrors `Module::setDataLayout`.
    pub fn set_data_layout(&mut self, layout: DataLayout) -> Result<(), crate::PublicationError> {
        let layout = std::sync::Arc::new(layout);
        self.publish_directive(|edit| *edit.core().data_layout.write(edit) = layout)
    }

    /// Set the target triple. Mirrors `Module::setTargetTriple`.
    pub fn set_target_triple(
        &mut self,
        triple: impl Into<String>,
    ) -> Result<(), crate::PublicationError> {
        let triple = triple.into();
        self.publish_directive(|edit| *edit.core().target_triple.write(edit) = Some(triple))
    }

    /// Remove the target triple directive.
    pub fn clear_target_triple(&mut self) -> Result<(), crate::PublicationError> {
        self.publish_directive(|edit| *edit.core().target_triple.write(edit) = None)
    }

    /// Replace the inline assembly, as in `Module::setModuleInlineAsm`.
    pub fn set_module_asm(
        &mut self,
        assembly: impl Into<String>,
    ) -> Result<(), crate::PublicationError> {
        let assembly = assembly.into();
        self.publish_directive(|edit| *edit.core().module_asm.write(edit) = assembly)
    }

    /// Append a line, as in `Module::appendModuleInlineAsm`.
    pub fn append_module_asm(
        &mut self,
        line: impl AsRef<str>,
    ) -> Result<(), crate::PublicationError> {
        let line = line.as_ref();
        self.publish_directive(|edit| {
            let mut assembly = edit.core().module_asm.write(edit);
            if !assembly.is_empty() && !assembly.ends_with('\n') {
                assembly.push('\n');
            }
            assembly.push_str(line);
        })
    }

    /// Define or replace a numbered attribute group for this module.
    pub fn set_attribute_group(&mut self, id: u32, storage: AttributeStorage) -> IrResult<()> {
        let core = self.module().core_ref();
        core.require_coherent()?;
        storage.require_owner(core.id())?;
        let groups = core.attribute_groups.borrow();
        let index = groups.binary_search_by_key(&id, |(slot, _)| *slot);
        if let Ok(index) = index
            && groups[index].1 == storage
        {
            return Ok(());
        }
        drop(groups);
        let edit = self.publication_authority().begin_semantic_edit()?;
        match index {
            Ok(index) => core.attribute_groups.write(&edit)[index].1 = storage,
            Err(index) => core
                .attribute_groups
                .write(&edit)
                .insert(index, (id, storage)),
        }
        edit.complete();
        Ok(())
    }

    /// Resolve function and call-site attribute groups in written order,
    /// mirroring `LLParser::validateEndOfModule`. Check every function's
    /// alignment before changing the first one. Numbered definitions remain
    /// available to textual slot mapping.
    pub fn resolve_attribute_groups(&mut self) -> IrResult<()> {
        let core = self.module().core_ref();
        core.require_coherent()?;
        let mut functions = Vec::new();
        let mut calls = Vec::new();
        for function in core.iter_functions::<B>() {
            let data = function.data();
            let groups = data.function_attr_groups();
            if !groups.is_empty() {
                let mut attributes = data.attributes().clone();
                core.merge_attribute_groups(&mut attributes, &groups);
                let mut align = function.align();
                if let Some(bytes) = attributes.int_value(AttrIndex::Function, AttrKind::Alignment)
                {
                    align = MaybeAlign::new(Align::new(bytes)?);
                    attributes.remove(AttrIndex::Function, AttrKind::Alignment);
                }
                functions.push((data, align, attributes));
            }
            for block in function.stored_basic_blocks() {
                for instruction in block.stored_instructions() {
                    let ValueKindData::Instruction(data) = &instruction.to_erased().data().kind
                    else {
                        continue;
                    };
                    let slot = match &data.kind {
                        InstructionKindData::Call(call) => &call.attrs,
                        InstructionKindData::Invoke(invoke) => &invoke.attrs,
                        InstructionKindData::CallBr(call) => &call.attrs,
                        _ => continue,
                    };
                    let attributes = core.context().call_attributes(slot.get());
                    if !attributes.function_attr_groups_slice().is_empty() {
                        calls.push((data, slot, attributes.resolving_groups(core)));
                    }
                }
            }
        }
        if functions.is_empty() && calls.is_empty() {
            return Ok(());
        }
        let edit = self.publication_authority().begin_semantic_edit()?;
        for (data, align, attributes) in functions {
            data.resolve_groups(&edit, align, attributes);
        }
        for (instruction, slot, attributes) in calls {
            instruction.invalidate_match();
            slot.set(&edit, edit.intern_call_attributes(attributes));
        }
        edit.complete();
        Ok(())
    }
}

impl PendingSemanticEdit<'_> {
    /// Keep only live PHIs outside function layouts in the auxiliary index.
    /// Their predecessor labels have no reverse SSA use edges. Creation and
    /// placement changes both arrive here under the instruction's edit.
    pub(super) fn index_phi_placement(&self, slot: ValueSlot) {
        let core = self.core();
        let ValueKindData::Instruction(inst) = &core.context().value_data(slot).kind else {
            return;
        };
        let in_function = inst.parent.get().is_some_and(|parent| {
            matches!(&core.context().value_data(parent).kind,
                ValueKindData::BasicBlock(block) if block.parent_id().is_some())
        });
        if !in_function && !inst.is_erased() {
            core.unplaced_phis.write(self).insert(slot);
        } else if !core.unplaced_phis.borrow().is_empty() {
            core.unplaced_phis.write(self).remove(&slot);
        }
    }

    /// A debug salvage may create a DIExpression while the surrounding
    /// erase already holds the publication guard. Only stored operands
    /// or locally built expression elements can reach this leaf.
    pub(super) fn push_specialized(
        &self,
        node: SpecializedMetadataNode<StoredBrand>,
    ) -> MetadataId<StoredBrand> {
        self.push_metadata(MetadataKind::Specialized(node))
    }
}

impl ModuleCore {
    /// A CFG plan projects the owning function, while these PHIs are outside
    /// every function. Consult their actual labels only on block removal.
    pub(super) fn unplaced_phi_refers_to(
        &self,
        removed: &std::collections::HashSet<ValueSlot>,
    ) -> bool {
        !removed.is_empty() && self.unplaced_phis.borrow().iter().any(|&slot| {
            let ValueKindData::Instruction(inst) = &self.context().value_data(slot).kind else {
                return false;
            };
            matches!(&inst.kind, InstructionKindData::Phi(phi)
                if !inst.is_erased() && phi.incoming.borrow().iter().any(|(_, block)| removed.contains(block)))
        })
    }

    #[inline]
    pub(super) fn require_coherent(&self) -> IrResult<()> {
        self.require_uninterrupted().map_err(Into::into)
    }

    #[inline]
    pub(super) fn require_uninterrupted(&self) -> Result<(), crate::MutationInterrupted> {
        if self.context().publishing_constant()
            || self.verification_state.get() == PassVerification::Interrupted
        {
            return Err(crate::MutationInterrupted);
        }
        Ok(())
    }

    /// Writing a constant user can change reverse uses without spending a
    /// body revision. Both publication paths must respect the same reader.
    #[inline]
    pub(super) fn require_publishable(&self) -> Result<(), crate::PublicationError> {
        self.require_uninterrupted()?;
        self.require_no_assembly_observation()
    }

    /// The caller has already checked owner coherence during value admission.
    #[inline]
    pub(super) fn require_no_assembly_observation(&self) -> Result<(), crate::PublicationError> {
        if self.printing_assembly.get() {
            return Err(crate::PublicationError::PrintingAssembly);
        }
        Ok(())
    }

    /// A fmt::Write implementation can hold the layout token and run arbitrary
    /// code while the printer borrows payloads. Scope this fence to the owner
    /// and the call stack. Nested formatting keeps the outer observation, and
    /// the sink never owns a guard that it could retain or forget.
    pub(super) fn with_assembly_observation(
        &self,
        render: impl FnOnce() -> core::fmt::Result,
    ) -> core::fmt::Result {
        struct Printing<'owner>(&'owner Cell<bool>);

        impl Drop for Printing<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }

        if self.printing_assembly.get() {
            return render();
        }
        self.printing_assembly.set(true);
        let _printing = Printing(&self.printing_assembly);
        render()
    }

    /// Check the known cost before the first independently visible layout.
    /// Each registration still obtains its own guard. A downstream callback
    /// may observe the module between registrations and may refuse after one.
    pub(super) fn check_signature_capacity(
        &self,
        registrations: u64,
        target: SignatureTarget,
    ) -> IrResult<()> {
        self.require_publishable()?;
        let after_types = self
            .edit_revision
            .get()
            .checked_add(registrations)
            .ok_or(IrError::EditRevisionExhausted)?;
        if matches!(target, SignatureTarget::PublishValue) && after_types == u64::MAX {
            return Err(IrError::EditRevisionExhausted);
        }
        Ok(())
    }
}

/// Top-level IR container.
pub(super) struct ModuleCore {
    id: ModuleId,
    // A verification generation is independent of the module's identity.
    // Managed passes preserve results inside one generation via their reports.
    verification_generation: VerificationGeneration,
    verification_state: Cell<PassVerification>,
    edit_revision: Cell<u64>,
    revision_observed: Cell<bool>,
    printing_assembly: Cell<bool>,
    /// Detached PHIs and PHIs in orphan blocks. No incoming edges are copied.
    unplaced_phis:
        crate::publication_cell::PublicationStorage<std::collections::HashSet<ValueSlot>>,
    name: String,
    /// `source_filename = "..."` directive. Optional; upstream stores an
    /// empty string for absence, but `Option` keeps the missing directive
    /// explicit on the Rust side.
    source_filename: crate::publication_cell::PublicationStorage<Option<std::sync::Arc<str>>>,
    ctx: Context,
    /// Functions defined in this module, in declaration order.
    /// A declaration appends the slot with the same pending edit that
    /// binds its name and installs its parameters.
    functions: PublicationStorage<Vec<ValueSlot>>,
    /// Globals defined in this module, in declaration order.
    /// Mirrors `Module::GlobalList`. Stored under the same shape as
    /// `functions` so the AsmWriter can iterate in source order.
    globals: PublicationStorage<Vec<ValueSlot>>,
    aliases: PublicationStorage<Vec<ValueSlot>>,
    ifuncs: PublicationStorage<Vec<ValueSlot>>,
    /// The one name table for every global value — functions, global
    /// variables, aliases and ifuncs share it, so they share one namespace
    /// and one unique-name counter. Mirrors `Module::ValSymTab`.
    symbol_table: ValueSymbolTable,
    /// Module-level COMDAT entries. Mirrors `Module::ComdatSymTab`.
    /// Stored in a `boxcar::Vec` for stable `&ComdatData` references
    /// under `&self`, so [`ComdatRef`](ComdatRef) can
    /// hand out borrows without runtime cell juggling.
    comdats: boxcar::Vec<ComdatData>,
    /// Name -> comdat-id table. Mirrors
    /// `Module::ComdatSymTab` lookup.
    comdat_by_name: PublicationStorage<HashMap<String, ComdatId>>,
    /// Parsed `target datalayout = "..."` directive. Default
    /// (empty string) when the module has no directive. Mirrors
    /// `Module::DL` in `IR/Module.h`.
    /// In an `Arc`, so the analyses that hold the module's layout share it,
    /// and its struct-layout cache, rather than clone it (a clone starts with
    /// an empty cache, as upstream's copy does).
    data_layout: crate::publication_cell::PublicationStorage<std::sync::Arc<DataLayout>>,
    /// `target triple = "..."` directive. Optional.
    target_triple: crate::publication_cell::PublicationStorage<Option<String>>,
    /// Module-level inline assembly. Mirrors `Module::ModuleAsm`.
    /// Stored as a single `String` joined by newlines (one entry
    /// per `module asm "..."` directive).
    module_asm: crate::publication_cell::PublicationStorage<String>,
    attribute_groups: PublicationStorage<Vec<(u32, AttributeStorage)>>,
    /// Module-level metadata node arena. Mirrors `LLVMContextImpl`'s
    /// metadata store (scoped to the module for simplicity).
    metadata: PublicationStorage<MetadataStore>,
    /// Named metadata nodes (`!llvm.module.flags`, `!llvm.ident`, ...).
    /// Mirrors `Module::NamedMDList`. Insertion order is preserved.
    named_metadata:
        crate::publication_cell::PublicationStorage<Vec<NamedMetadataNode<StoredBrand>>>,
    /// Uniquing cache for [`metadata_as_value`](LayoutToken::metadata_as_value):
    /// maps a metadata node to its wrapping value so repeated wraps of the
    /// same node return the identical `Value`. Mirrors LLVM's uniqued
    /// `MetadataAsValue::get`.
    metadata_as_value_cache: PublicationStorage<std::collections::HashMap<MetadataSlot, ValueSlot>>,
    /// Monotonic id source for [`crate::ssa_builder::SsaBuilder`] instances
    /// created against this module. Mirrors the module-scoped counter shape
    /// of [`ModuleId::fresh`], but per-module (an `SsaBuilderId` only needs
    /// to disambiguate builders within one module, not process-globally).
    next_ssa_builder_id: core::cell::Cell<u64>,
    /// Alive exactly as long as this module: a `DataLayout`'s struct-layout
    /// map holds a `Weak` of it per module, and drops a module's layouts once
    /// it is dead (`data_layout.rs::StructLayoutMap`).
    liveness: std::sync::Arc<()>,
}

/// Linear module token carrying a brand `B` and verification state `S`.
///
/// The token **owns** its `ModuleCore` and borrows nothing, so it has no
/// lifetime parameter at all: a `Module` *is* the storage, not a borrow of
/// storage parked in some caller's frame. That is what lets the token be moved
/// — returned from a builder function, stored in a struct field, collected into
/// a `Vec`, sent across a thread boundary — instead of being pinned to the
/// stack frame that created it.
///
/// Handles are the borrowing half: `m.resolve(id)?` hands back a `Value<'a, B>`
/// whose `'a` is a borrow *of this token*, so the borrow checker still knows a
/// live handle keeps the module alive. The region lives on the handle, where it
/// describes a real borrow, rather than on the module, where it described
/// nothing.
///
/// `Module` deliberately has **no** `Drop` impl: the typestate transitions
/// ([`verify`](Self::verify), [`unverify`](Self::unverify)) move the owned core
/// out of `self` into the new-state token, which `Drop` would forbid (E0509).
/// The brand registration still has to be released when the token dies — that
/// `Drop` lives on the brand-registration *field* instead, which is legal
/// precisely because a `Drop` field does not block moving fields out of a
/// non-`Drop` struct.
///
/// # `Send`
///
/// The brand is stored as `Invariant<B>` = `PhantomData<fn(B) -> B>`, which is
/// `Send + Sync` whatever `B` is — so a module is `Send` even under a brand type
/// that is deliberately `!Send`. `ModuleCore`'s interior mutability is `RefCell`
/// (not `Sync`), so a module is `Send` but **not** `Sync`: it moves between
/// threads, it is not shared between them.
pub struct Module<B: ModuleBrand, S = Unverified> {
    core: Box<ModuleCore>,
    /// Live claim on `B` in the process-global registry, for the tokens that
    /// hold one. `None` for registry-exempt tokens: [`Module::dynamic`]
    /// ([`DynBrand`]).
    ///
    /// Moved along by every typestate transition, so a claim is released
    /// exactly once — when the last token over this module is dropped.
    registration: Option<BrandGuard<B>>,
    _brand: Invariant<B>,
    _state: PhantomData<S>,
}

/// A **summary**, deliberately not the module's IR.
///
/// [`Display`](core::fmt::Display) already prints the whole `.ll` file; a `Debug`
/// that forwarded to it would splice thousands of lines into every `dbg!`,
/// every `assert_eq!` failure on a struct that happens to hold a module, and
/// every `{:?}` on a `Result<Module<B>, _>`. So this prints the identity and
/// the shape — name, id, counts, verification state — and nothing that grows
/// with the IR.
///
/// The `S: 'static` bound is what lets the typestate be *named*: both
/// typestate markers are `'static` uninhabited enums, so a [`TypeId`]
/// comparison recovers which one is in play without a new trait or an `as`
/// cast.
///
/// [`TypeId`]: core::any::TypeId
impl<B: ModuleBrand, S: 'static> core::fmt::Debug for Module<B, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use core::any::TypeId;

        let state = if TypeId::of::<S>() == TypeId::of::<Verified>() {
            "Verified"
        } else if TypeId::of::<S>() == TypeId::of::<Unverified>() {
            "Unverified"
        } else {
            // Unreachable in practice — no constructor mints a module in any
            // other typestate — but a `Debug` impl must never panic, so name
            // the type rather than assert about it.
            core::any::type_name::<S>()
        };

        // `try_borrow`, not `borrow`: printing a module from inside a mutator
        // that is holding one of these lists open must degrade to a marker,
        // never panic. `Debug` is what a user reaches for *while* debugging.
        struct Count(Option<usize>);
        impl core::fmt::Debug for Count {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                match self.0 {
                    Some(n) => core::fmt::Debug::fmt(&n, f),
                    None => f.write_str("<borrowed>"),
                }
            }
        }
        fn count<T>(cell: &PublicationStorage<Vec<T>>) -> Count {
            Count(cell.try_borrow().ok().map(|list| list.len()))
        }

        f.debug_struct("Module")
            .field("name", &self.core.name())
            .field("id", &self.core.id())
            .field("functions", &count(&self.core.functions))
            .field("globals", &count(&self.core.globals))
            .field("state", &state)
            .finish()
    }
}

impl<'ctx> ModuleCore {
    /// A token that is dead once this module is dropped.
    pub(crate) fn liveness(&self) -> std::sync::Weak<()> {
        std::sync::Arc::downgrade(&self.liveness)
    }

    /// Construct empty storage with the identity reserved by the constructor.
    fn new(name: String, id: ModuleId) -> Self {
        Self {
            id,
            verification_generation: VerificationGeneration(0),
            verification_state: Cell::new(PassVerification::Required),
            edit_revision: Cell::new(0),
            revision_observed: Cell::new(false),
            printing_assembly: Cell::new(false),
            unplaced_phis: crate::publication_cell::PublicationStorage::new(
                std::collections::HashSet::new(),
            ),
            name,
            source_filename: crate::publication_cell::PublicationStorage::new(None),
            ctx: Context::new(),
            functions: PublicationStorage::new(Vec::new()),
            globals: PublicationStorage::new(Vec::new()),
            aliases: PublicationStorage::new(Vec::new()),
            ifuncs: PublicationStorage::new(Vec::new()),
            symbol_table: ValueSymbolTable::new(),
            comdats: boxcar::Vec::new(),
            comdat_by_name: PublicationStorage::new(HashMap::new()),
            data_layout: crate::publication_cell::PublicationStorage::new(std::sync::Arc::new(
                DataLayout::default(),
            )),
            target_triple: crate::publication_cell::PublicationStorage::new(None),
            module_asm: crate::publication_cell::PublicationStorage::new(String::new()),
            attribute_groups: PublicationStorage::new(Vec::new()),
            metadata: PublicationStorage::new(MetadataStore::default()),
            named_metadata: crate::publication_cell::PublicationStorage::new(Vec::new()),
            metadata_as_value_cache: PublicationStorage::new(std::collections::HashMap::new()),
            next_ssa_builder_id: core::cell::Cell::new(0),
            liveness: std::sync::Arc::new(()),
        }
    }

    /// Module identifier (the human-readable name).
    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }
    /// `source_filename = "..."` directive. Mirrors
    /// `Module::getSourceFileName`.
    pub fn source_filename(&self) -> Option<std::sync::Arc<str>> {
        self.source_filename.borrow().clone()
    }

    /// This module's globally-unique id.
    #[inline]
    pub fn id(&self) -> ModuleId {
        self.id
    }

    /// Crate-internal access to the interning context.
    #[inline]
    pub(super) fn context(&self) -> &Context {
        &self.ctx
    }

    /// Allocate the next per-module [`crate::ssa_builder::SsaBuilderId`].
    /// Fetch-and-increment, like the other id counters in this file.
    #[inline]
    pub(super) fn next_ssa_builder_id(&self) -> IrResult<u64> {
        let id = self.next_ssa_builder_id.get();
        self.next_ssa_builder_id
            .set(id.checked_add(1).ok_or(IrError::SsaIdentityExhausted)?);
        Ok(id)
    }

    /// Named-struct type ids in declaration order. The printer turns each
    /// into a [`Type`](crate::r#type::Type) via `Type::new(id, self)` to emit
    /// the `%Name = type {...}` identity block.
    #[inline]
    pub(super) fn iter_named_struct_ids(&self) -> Vec<TypeSlot> {
        self.ctx.iter_named_structs()
    }

    // ---- Primitive type constructors ----
    //
    // Slot sources: a bare core proves no authority, so each answers at
    // [`ReadOnly`]. A caller that builds with the type mints it through the
    // reference it holds (R12) — `ModuleRef::<B, C>::i32_type` and friends.

    /// `void`.
    pub fn void_type<B: ModuleBrand + 'ctx>(&'ctx self) -> VoidType<'ctx, B, ReadOnly> {
        VoidType::new(self.ctx.void(), self)
    }

    /// `label`.
    pub fn label_type<B: ModuleBrand + 'ctx>(&'ctx self) -> LabelType<'ctx, B, ReadOnly> {
        LabelType::new(self.ctx.label(), self)
    }

    /// `token`.
    pub fn token_type<B: ModuleBrand + 'ctx>(&'ctx self) -> TokenType<'ctx, B, ReadOnly> {
        TokenType::new(self.ctx.token(), self)
    }

    // ---- Integer types ----

    pub fn i32_type<B: ModuleBrand + 'ctx>(&'ctx self) -> IntType<'ctx, i32, B, ReadOnly> {
        IntType::new(self.ctx.int_type(32), self)
    }
    pub fn i64_type<B: ModuleBrand + 'ctx>(&'ctx self) -> IntType<'ctx, i64, B, ReadOnly> {
        IntType::new(self.ctx.int_type(64), self)
    }

    // ---- Pointer / typed-pointer ----

    /// Opaque pointer in address space `addr_space` (`0` = default).
    pub fn ptr_type<B: ModuleBrand + 'ctx>(
        &'ctx self,
        addr_space: AddressSpace,
    ) -> PointerType<'ctx, crate::SpaceDyn, B, ReadOnly> {
        PointerType::new(self.ctx.ptr_type(addr_space), self)
    }

    // ---- Array / vector ----

    // NB: unlike `int_type_n` (which the width-marker projection in
    // `int_width.rs` reaches via `module.module().int_type_n()`), the
    // element-marker projection lives in `element.rs` and does not route
    // through a `ModuleCore` vector constructor, so there is no
    // `ModuleCore::vector_type_n` — the public `Module::vector_type_n`
    // (below) is the only const-generic vector entry point.
}

// ---- Function creation ----

// A declaration needs a live global authoring loan. The private storage
// operations below require the guard for the particular publication.
struct PreparedIntrinsic {
    identity: IntrinsicFunctionData,
    attributes: AttributeStorage,
    address_space: AddressSpace,
}

impl<'edit, 'ctx, B: ModuleBrand> Globals<'edit, 'ctx, B> {
    /// Configure a declaration, retaining this loan through [`FunctionBuilder::build`].
    pub fn function_builder<R, Name>(
        self,
        name: Name,
        signature: FunctionType<'ctx, B, impl Capability>,
    ) -> FunctionBuilder<'edit, 'ctx, R, B>
    where
        R: ReturnMarker,
        Name: Into<String>,
    {
        FunctionBuilder::new(self, name, signature)
    }

    /// Declare a typed function `Ret @name(Params...)`, returning its storable
    /// [`TypedFunctionId`]. Resolve it back into the borrowing
    /// [`TypedFunctionValue`] facade with [`Module::resolve`].
    ///
    /// The signature, arity and return type are checked before publication.
    /// Custom [`FunctionParamList::validate`] and parameter retention hooks
    /// take an actual function. If a hook refuses, the raw declaration remains
    /// in the module and no typed ID is returned.
    pub fn add_typed_function<Ret, Params, Name>(
        self,
        name: Name,
        linkage: Linkage,
    ) -> IrResult<TypedFunctionId<Ret, Params, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        Name: AsRef<str>,
    {
        let name = name.as_ref();
        self.check_function_name(name)?;
        let signature = self.module().typed_function_type::<Ret, Params>(
            self.publication_authority(),
            false,
            SignatureTarget::PublishValue,
        )?;
        crate::function_signature::check_schema::<Ret, Params, _>(signature)?;
        let function = self.declare_function::<Ret::Marker>(name, signature, linkage)?;
        TypedFunctionValue::<Ret, Params, B>::from_checked_signature(function).map(|f| f.id())
    }

    /// Declare a typed function from a Rust function-pointer schema, returning
    /// its storable [`TypedFunctionId`].
    pub fn add_typed_function_of<Sig, Name>(
        self,
        name: Name,
        linkage: Linkage,
    ) -> IrResult<TypedFunctionId<Sig::Ret, Sig::Params, B>>
    where
        Sig: FunctionSignature,
        Name: AsRef<str>,
    {
        self.add_typed_function::<Sig::Ret, Sig::Params, _>(name, linkage)
    }

    /// Declare a variadic typed function `Ret @name(Params..., ...)`,
    /// returning its storable [`TypedVarArgsFunctionId`]. Resolve it back into
    /// the borrowing [`crate::function_signature::TypedVarArgsFunctionValue`]
    /// facade with [`Module::resolve`].
    ///
    /// The signature, arity and return type are checked before publication.
    /// Custom [`FunctionParamList::validate`] and parameter retention hooks
    /// take an actual function. If a hook refuses, the raw declaration remains
    /// in the module and no typed ID is returned.
    pub fn add_typed_varargs_function<Ret, Params, Name>(
        self,
        name: Name,
        linkage: Linkage,
    ) -> IrResult<TypedVarArgsFunctionId<Ret, Params, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        Name: AsRef<str>,
    {
        let name = name.as_ref();
        self.check_function_name(name)?;
        let signature = self.module().typed_function_type::<Ret, Params>(
            self.publication_authority(),
            true,
            SignatureTarget::PublishValue,
        )?;
        crate::function_signature::check_schema::<Ret, Params, _>(signature)?;
        let function = self.declare_function::<Ret::Marker>(name, signature, linkage)?;
        TypedVarArgsFunctionValue::<Ret, Params, B>::from_checked_signature(function)
            .map(|f| f.id())
    }

    /// Declare a variadic typed function from a Rust function-pointer schema,
    /// returning its storable [`TypedVarArgsFunctionId`].
    pub fn add_typed_varargs_function_of<Sig, Name>(
        self,
        name: Name,
        linkage: Linkage,
    ) -> IrResult<TypedVarArgsFunctionId<Sig::Ret, Sig::Params, B>>
    where
        Sig: FunctionSignature,
        Name: AsRef<str>,
    {
        self.add_typed_varargs_function::<Sig::Ret, Sig::Params, _>(name, linkage)
    }

    /// The refusals [`declare_function`](Self::declare_function) has, which
    /// read only the name. A typed constructor asks first, so a refused name
    /// mints no part of its signature.
    fn check_function_name(&self, name: &str) -> IrResult<()> {
        self.module().core.require_coherent()?;
        ValueSymbolTable::validate_name(name)?;
        reject_reserved_intrinsic_name(name)?;
        if !name.is_empty() && self.module().core.named_value(name).is_some() {
            return Err(IrError::DuplicateFunctionName {
                name: name.to_owned(),
            });
        }
        if self.module().core.edit_revision.get() == u64::MAX {
            return Err(IrError::EditRevisionExhausted);
        }
        Ok(())
    }

    /// Publish an ordinary declaration. A configured [`FunctionBuilder`]
    /// shares the same preflight but retains the edit through its final writes.
    fn declare_function<R>(
        self,
        name: &str,
        signature: FunctionType<'ctx, B>,
        linkage: Linkage,
    ) -> IrResult<FunctionValue<'ctx, R, B>>
    where
        R: ReturnMarker,
    {
        let (function, edit) = self.add_function_checked::<R>(name, signature, linkage)?;
        edit.complete();
        Ok(function)
    }

    /// Add a function whose return marker is erased to [`Dyn`].
    ///
    /// The honest erased declaration path: it takes a runtime [`FunctionType`] and
    /// returns a `FunctionId<Dyn>`. Unlike [`add_typed_function`](Self::add_typed_function) it
    /// carries no static return marker. `Dyn` matches
    /// every signature by definition. Use this for the parser and runtime-schema-driven
    /// tooling; for statically-typed authoring prefer
    /// [`add_typed_function`](Self::add_typed_function), whose turbofish *is* the schema
    /// (no separate `FunctionType`, and its parameters come back typed).
    ///
    /// Resolve the id back into a borrowing [`FunctionValue`] with
    /// [`Module::resolve`].
    ///
    /// Errors with [`IrError::ForeignType`] if `signature` belongs to another
    /// module.
    pub fn add_function_dyn<Name>(
        self,
        name: Name,
        signature: FunctionType<'ctx, B, impl Capability>,
        linkage: Linkage,
    ) -> IrResult<FunctionId<Dyn, B>>
    where
        Name: AsRef<str>,
    {
        // Boundary: the caller's signature, admitted against this module before
        // the function is declared (`ForeignType`).
        let signature = signature.admitted_at(self.module())?;
        // `R = Dyn` matches every signature, so no return-marker check is needed.
        self.declare_function::<Dyn>(name.as_ref(), signature, linkage)
            .map(|f| f.id())
    }

    /// Return the existing declaration for `descriptor`, or insert its canonical
    /// generated declaration. Mirrors `Intrinsic::getOrInsertDeclaration`: a
    /// function of the intrinsic's type that holds the name is returned, a
    /// definition included; a function of another type is renamed
    /// `<name>.invalid` (uniqued on a clash) and a fresh declaration takes the
    /// name. No argument is named: the TableGen `ArgName`s are pretty-printer
    /// data, which the printer reads at each call site.
    ///
    /// # Errors
    ///
    /// Each before anything is declared or renamed:
    /// [`IrError::ForeignType`] if an overload type of `descriptor` belongs to
    /// another module; [`IrError::InvalidOperation`] if an overload type is an
    /// unnamed struct without a body, which has no mangled spelling;
    /// [`IrError::DuplicateFunctionName`] if a global variable, alias or ifunc
    /// holds the name, where upstream's `cast<Function>` asserts;
    /// [`IrError::IntrinsicSignatureMismatch`] if the generated signature or
    /// declaration attributes cannot be built, or if a function of the right
    /// type holds the name without this intrinsic's identity, which upstream
    /// has no counterpart for (`docs/divergences.md`, the
    /// `getOrInsertIntrinsicDeclarationImpl` entry).
    pub fn get_or_insert_intrinsic_declaration<C: Capability>(
        self,
        descriptor: &IntrinsicDescriptor<'ctx, B, C>,
    ) -> IrResult<FunctionId<Dyn, B>> {
        let space = self.module().core.data_layout().program_addr_space();
        self.intrinsic_declaration_in(descriptor, space)
            .map(|function| function.id())
    }

    /// [`Self::get_or_insert_intrinsic_declaration`] for the descriptor
    /// [`IntrinsicDescriptor::new`] builds from `id` and `overloads`.
    ///
    /// # Errors
    ///
    /// [`IntrinsicDescriptor::new`]'s — [`IrError::ForeignType`] if the
    /// overloads belong to more than one module,
    /// [`IrError::IntrinsicSignatureMismatch`] if they do not fit the
    /// intrinsic — then [`Self::get_or_insert_intrinsic_declaration`]'s,
    /// [`IrError::ForeignType`] included when the overloads belong to another
    /// module than this one.
    ///
    /// The overloads are `Mutable` types, so `by_id(id, [])` infers. A caller
    /// holds this module, so a `ReadOnly` overload is re-minted with
    /// [`Module::admit_type`]; or the overloads, of either capability, go
    /// through [`IntrinsicDescriptor::new`] and
    /// [`Self::get_or_insert_intrinsic_declaration`], which both take them.
    pub fn get_or_insert_intrinsic_declaration_by_id<Overloads>(
        self,
        id: IntrinsicId,
        overloads: Overloads,
    ) -> IrResult<FunctionId<Dyn, B>>
    where
        Overloads: Into<Box<[Type<'ctx, B>]>>,
    {
        let descriptor = IntrinsicDescriptor::new(id, overloads)?;
        self.get_or_insert_intrinsic_declaration(&descriptor)
    }

    /// [`Self::get_or_insert_intrinsic_declaration`] for the overloads
    /// `return_type` and `argument_types` imply. Mirrors
    /// `Intrinsic::getOrInsertDeclaration(M, ID, RetTy, ArgTys)`: a
    /// non-overloaded intrinsic ignores the signature, and a variadic one is
    /// given its fixed argument types.
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidTypeComponent`] or [`IrError::ForeignType`] if the
    /// signature is no function type of this module;
    /// [`IrError::IntrinsicSignatureMismatch`] if no overload fits it, where
    /// upstream asserts; then [`Self::get_or_insert_intrinsic_declaration`]'s.
    pub fn get_or_insert_intrinsic_declaration_by_signature<R, I, T>(
        self,
        id: IntrinsicId,
        return_type: R,
        argument_types: I,
    ) -> IrResult<FunctionId<Dyn, B>>
    where
        R: IrType<'ctx, B>,
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
    {
        self.intrinsic_by_signature(id, return_type, argument_types)
            .map(|function| function.id())
    }

    /// [`Self::get_or_insert_intrinsic_declaration`] for the intrinsic `name`
    /// spells, overload suffix included (`llvm.abs.i32`).
    ///
    /// # Errors
    ///
    /// [`IrError::UnknownIntrinsic`] if no intrinsic has the name;
    /// [`IrError::IntrinsicSignatureMismatch`] if its overload suffix does not
    /// demangle to a signature of that intrinsic; then
    /// [`Self::get_or_insert_intrinsic_declaration`]'s.
    pub fn get_or_insert_intrinsic_declaration_by_name<Name>(
        self,
        name: Name,
    ) -> IrResult<FunctionId<Dyn, B>>
    where
        Name: AsRef<str>,
    {
        let name = name.as_ref();
        let id = IntrinsicId::lookup(name).ok_or_else(|| IrError::UnknownIntrinsic {
            name: name.to_owned(),
        })?;
        let descriptor = descriptor_for_name(self.module(), id, name)?;
        self.get_or_insert_intrinsic_declaration(&descriptor)
    }

    /// Begin a declaration only after validating the concrete marker and name.
    /// Even a custom `FunctionReturn` which accepts its own raw type must
    /// satisfy the sealed marker independently.
    pub(super) fn add_function_checked<R: ReturnMarker>(
        self,
        name: &str,
        signature: FunctionType<'ctx, B>,
        linkage: Linkage,
    ) -> IrResult<(FunctionValue<'ctx, R, B>, PendingSemanticEdit<'ctx>)> {
        self.check_function_name(name)?;
        let module = self.module();
        crate::function::require_return_marker::<R, _>(signature.return_type())?;
        let edit = self.publication_authority().begin_semantic_edit()?;
        let function = module.push_function(&edit, name, signature, linkage, None);
        Ok((function, edit))
    }

    pub(crate) fn intrinsic_declaration_in<C: Capability>(
        self,
        descriptor: &IntrinsicDescriptor<'ctx, B, C>,
        address_space: AddressSpace,
    ) -> IrResult<FunctionValue<'ctx, Dyn, B>> {
        let module = self.module();
        // Boundary: the descriptor's overload types — the caller's, for
        // `get_or_insert_intrinsic_declaration_by_id` — admitted against this
        // module before a signature is built from them or they are stored.
        descriptor.admit_overloads(module.id())?;
        // Ports `getOrInsertIntrinsicDeclarationImpl` (`lib/IR/Intrinsics.cpp`),
        // which both `Intrinsic::getOrInsertDeclaration` overloads end in.
        // `Name` is `Intrinsic::getName(id[, Tys, M, FT])`; `FT` is the
        // descriptor's function type.
        //
        // Upstream's control flow and branch order are kept. What is llvmkit's
        // alone is where the refusals sit: upstream's routine cannot fail, and
        // llvmkit's can, so every value a step that can refuse produces — the
        // name, the signature, the attributes, and in the `.invalid` arm the
        // admitted rename — is computed before the step that uses it. The
        // first `getOrInsertFunction` declares only when no global value holds
        // the name, and then nothing after it can refuse (the cast sees a
        // function, of the intrinsic's type and identity). The `.invalid` arm's
        // mutations run in `rename_invalid_and_redeclare`, whose signature
        // returns no `IrResult`: an error after the rename is not a state this
        // routine avoids but one it cannot express.
        let name = descriptor.mangled_name()?;
        let signature = descriptor.function_type_ref(module)?;
        // The `Intrinsic::getAttributes` and the id that `Function`'s
        // constructor gives a declaration `getOrInsertFunction` creates.
        // Upstream's cannot fail; llvmkit's `declaration_attributes` can refuse
        // an attribute its model cannot build, so it runs here.
        let attributes = descriptor.declaration_attributes(signature)?;
        let prepared = PreparedIntrinsic {
            identity: descriptor.to_function_data(),
            attributes,
            address_space,
        };
        // `Function *F = cast<Function>(M->getOrInsertFunction(Name,
        // FT).getCallee());` — the cast refuses before anything is declared,
        // since a declaration it would see is a function.
        module.core.require_coherent()?;
        let Some(holder) = module.core.named_value(&name) else {
            let edit = self.publication_authority().begin_semantic_edit()?;
            let declared =
                module.push_function(&edit, &name, signature, Linkage::External, Some(prepared));
            edit.complete();
            return Ok(declared);
        };
        let function = module.function_holding_intrinsic_name(holder, &name)?;
        // `if (F->getFunctionType() == FT) return F;` — a definition included.
        if function.signature() == signature {
            // llvmkit-only, and no upstream arm: refuse a same-named function
            // of the right type whose stored identity is not this descriptor.
            // Upstream's identity is the name alone, so its `F` here is always
            // the intrinsic. Where the holder lacks the identity because its
            // name's overload suffix does not demangle to this signature,
            // `IntrinsicCallBuilder::build` could not recover one either
            // (`descriptor_for_callee`'s by-name fallback fails the same way),
            // and it emits its call before it checks: returning the holder
            // would turn that check into an error after a mutation
            // (`docs/divergences.md`, the `getOrInsertIntrinsicDeclarationImpl`
            // entry, which also records what else this guard refuses).
            // Compared at one capability (R8): the caller's descriptor may be
            // of either.
            if function.intrinsic_descriptor().map(|held| held.read_only())
                != Some(descriptor.read_only())
            {
                return Err(IrError::IntrinsicSignatureMismatch { name });
            }
            return Ok(function);
        }
        // "It's possible that a declaration for this intrinsic already exists
        // with an incorrect signature … rename the invalid declaration and
        // insert a new one with the correct signature." Select the final
        // spelling before opening the edit that covers both changes.
        let invalid_name = format!("{}.invalid", function.name().unwrap_or_default());
        let rename = function.as_erased().admit_rename(&invalid_name)?;
        let edit = self.publication_authority().begin_semantic_edit()?;
        let declared =
            module.rename_invalid_and_redeclare(&edit, rename, &name, signature, prepared);
        edit.complete();
        Ok(declared)
    }

    /// Mirrors `Intrinsic::getOrInsertDeclaration(M, ID, RetTy, ArgTys)`: a
    /// non-overloaded intrinsic ignores the signature, and an overloaded one
    /// deduces its overload types from it, variadic if the table says so.
    /// Upstream asserts the signature matches; here it is an error.
    pub(crate) fn intrinsic_by_signature<R, I, T>(
        self,
        id: IntrinsicId,
        return_type: R,
        argument_types: I,
    ) -> IrResult<FunctionValue<'ctx, Dyn, B>>
    where
        R: IrType<'ctx, B>,
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
    {
        let module = self.module();
        let space = module.core.data_layout().program_addr_space();
        // If the intrinsic is not overloaded, use the non-overloaded version.
        if !id.is_overloaded() {
            let descriptor = IntrinsicDescriptor::<B>::new(id, [])?;
            return self.intrinsic_declaration_in(&descriptor, space);
        }

        let fn_ty = module.raw_function_type(return_type, argument_types, false)?;

        // Automatically determine the overloaded types.
        let mut matched = match_intrinsic_fixed_types(id, module, fn_ty)?;

        // If intrinsic requires vararg, recreate the FunctionType accordingly.
        let fn_ty = if matched.var_arg_matches(true) {
            module.raw_function_type(fn_ty.return_type(), fn_ty.params(), true)?
        } else {
            fn_ty
        };

        let overloads = matched.into_overloads(id, module, fn_ty)?;
        let descriptor = IntrinsicDescriptor::new(id, overloads)?;
        self.intrinsic_declaration_in(&descriptor, space)
    }
}

impl<'ctx, B: ModuleBrand> ModuleRef<'ctx, B> {
    fn typed_function_type<Ret, Params>(
        self,
        authority: PublicationAuthority<'_, 'ctx>,
        variadic: bool,
        target: SignatureTarget,
    ) -> IrResult<FunctionType<'ctx, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
    {
        let mut types = crate::SignatureTypes::new(self, authority)?;
        plan_signature_mint::<Ret, Params, B>(self.read_only(), authority, target)?;
        let ret = Ret::ir_type(&mut types)?;
        let params = Params::ir_types(&mut types)?;
        self.raw_function_type(ret, params, variadic)
    }

    fn push_function<R>(
        self,
        edit: &PendingSemanticEdit<'_>,
        name: &str,
        signature: FunctionType<'ctx, B>,
        linkage: Linkage,
        prepared: Option<PreparedIntrinsic>,
    ) -> FunctionValue<'ctx, R, B>
    where
        R: ReturnMarker,
    {
        // Infallible: every check — the name, the signature, the attributes —
        // is the caller's, made before this pushes anything.
        // Internal: every caller admitted `signature` against this module
        // (`add_function_dyn`, `FunctionBuilder::build`) or minted it here.
        let signature_id = signature.slot_trusting_same_module();

        // `intrinsic` is the identity `Function`'s constructor computes from
        // the name; the one caller that passes one minted it for this name.
        // `Function::Create(Ty, Linkage, N, M)`, and `getOrInsertFunction`'s
        // own spelling of it: with no address space given, the data layout's
        // program address space.
        let (intrinsic, attributes, address_space) = match prepared {
            Some(data) => (Some(data.identity), data.attributes, data.address_space),
            None => (
                None,
                AttributeStorage::default(),
                self.core.data_layout().program_addr_space(),
            ),
        };
        let fn_data = FunctionData::new(
            signature_id,
            linkage,
            address_space,
            crate::CallingConv::default(),
            intrinsic,
            attributes,
        );
        let fn_id = edit.push_value(ValueData {
            ty: signature_id,
            name: PublicationStorage::new(None),
            debug_loc: None,
            kind: ValueKindData::Function(Box::new(fn_data)),
            use_list: UseListStorage::new(),
        });

        let param_types: Vec<TypeSlot> = signature
            .params()
            .map(|t| t.slot_trusting_same_module())
            .collect();
        let mut arg_ids = Vec::with_capacity(param_types.len());
        for (slot, &ty) in param_types.iter().enumerate() {
            let slot_u32 = u32::try_from(slot)
                .unwrap_or_else(|_| unreachable!("function parameter slot exceeds u32::MAX"));
            let id = edit.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Argument {
                    parent_fn: fn_id,
                    slot: slot_u32,
                },
                use_list: UseListStorage::new(),
            });
            arg_ids.push(id);
        }

        let fn_value_data = self.core.ctx.value_data(fn_id);
        let fn_inner = match &fn_value_data.kind {
            ValueKindData::Function(f) => f,
            _ => unreachable!("function arena push returned the inserted function variant"),
        };
        *fn_inner.args.write(edit) = arg_ids.into_boxed_slice();

        self.core.functions.write(edit).push(fn_id);
        // `getFunctionList().push_back(this)` in `Function`'s constructor:
        // `SymbolTableListTraits::addNodeToList` then
        // `ValueSymbolTable::reinsertValue` put the name in the module's
        // table, uniquing a clash. (`GlobalValue`'s constructor runs
        // `setName(Name)` before there is a parent, so `getSymTab` hands it no
        // table.) Every caller refused a taken name against this same table,
        // so the name is taken as given.
        self.core.bind_global_name(edit, fn_id, name);
        FunctionValue::<'ctx, R, B>::from_parts_unchecked(fn_id, self)
    }

    /// The `.invalid` arm's mutations, from values its caller has already
    /// computed: `F->setName(F->getName() + ".invalid")`, then
    /// `return cast<Function>(M->getOrInsertFunction(Name, FT).getCallee())`.
    /// Infallible by signature — the reason this step is a function of its
    /// own: an error after the rename cannot be written here.
    fn rename_invalid_and_redeclare(
        self,
        edit: &PendingSemanticEdit<'_>,
        rename: AdmittedRename<'ctx, B, Mutable>,
        name: &str,
        signature: FunctionType<'ctx, B>,
        prepared: PreparedIntrinsic,
    ) -> FunctionValue<'ctx, Dyn, B> {
        // `F->setName(F->getName() + ".invalid");` — the one `setName` port,
        // `updateAfterNameChange` tail included.
        rename.apply(edit);
        // `return cast<Function>(M->getOrInsertFunction(Name,
        // FT).getCallee());`. The rename moved `F`, the one holder of `Name`,
        // to a name that is not `Name` (it ends in `.invalid`, uniqued or not),
        // so `getOrInsertFunction` reaches `Function::Create` and the cast
        // holds by construction.
        self.push_function(edit, name, signature, Linkage::External, Some(prepared))
    }

    /// `cast<Function>` on what `getOrInsertFunction` returned: an assertion
    /// when a global variable, alias or ifunc holds the name. Refused here
    /// with [`IrError::DuplicateFunctionName`] instead — hardening of an
    /// assert, not a divergence.
    fn function_holding_intrinsic_name(
        self,
        holder: ValueSlot,
        name: &str,
    ) -> IrResult<FunctionValue<'ctx, Dyn, B>> {
        if !matches!(self.value_data(holder).kind, ValueKindData::Function(_)) {
            return Err(IrError::DuplicateFunctionName {
                name: name.to_owned(),
            });
        }
        Ok(FunctionValue::<'ctx, Dyn, B>::from_parts_unchecked(
            holder, self,
        ))
    }
}

impl<'ctx> ModuleCore {
    /// Iterate the module's functions in declaration order, widened
    /// to [`Dyn`](Dyn), at [`ReadOnly`]: a bare core proves no authority.
    /// Mirrors `Module::functions`.
    pub fn iter_functions<B: ModuleBrand + 'ctx>(
        &'ctx self,
    ) -> impl ExactSizeIterator<Item = FunctionValue<'ctx, Dyn, B, ReadOnly>>
    + DoubleEndedIterator
    + FusedIterator
    + 'ctx {
        let ids: Vec<ValueSlot> = self.functions.borrow().clone();
        ids.into_iter()
            .map(move |id| FunctionValue::from_parts_unchecked(id, ModuleRef::new(self)))
    }

    /// Count linked instructions directly. No consumer callbacks run during
    /// the count, so the function and block lists need no snapshots.
    fn stored_instruction_count(&self) -> usize {
        let module = ModuleRef::<StoredBrand, ReadOnly>::new(self);
        self.functions
            .borrow()
            .iter()
            .map(|&slot| {
                let function =
                    FunctionValue::<Dyn, StoredBrand, ReadOnly>::from_parts_unchecked(slot, module);
                super::basic_block::count_instructions(function)
            })
            .sum()
    }

    // ---- Verification (Phase F) ----

    /// Iterate the module's globals in declaration order. Mirrors
    /// `Module::globals`.
    pub fn iter_globals<B: ModuleBrand + 'ctx>(
        &'ctx self,
    ) -> impl ExactSizeIterator<Item = GlobalVariable<'ctx, B, ReadOnly>>
    + DoubleEndedIterator
    + FusedIterator
    + 'ctx {
        ModuleRef::<B, ReadOnly>::new(self).globals()
    }

    /// The module's aliases in declaration order, at [`ReadOnly`].
    pub fn iter_aliases<B: ModuleBrand + 'ctx>(
        &'ctx self,
    ) -> impl ExactSizeIterator<Item = GlobalAlias<'ctx, B, ReadOnly>>
    + DoubleEndedIterator
    + FusedIterator
    + 'ctx {
        let ids: Vec<ValueSlot> = self.aliases.borrow().clone();
        ids.into_iter().map(move |id| {
            let value_data = self.ctx.value_data(id);
            GlobalAlias::from_parts_unchecked(id, ModuleRef::new(self), value_data.ty)
        })
    }

    pub fn alias_empty(&self) -> bool {
        self.aliases.borrow().is_empty()
    }

    /// The module's ifuncs in declaration order, at [`ReadOnly`].
    pub fn iter_ifuncs<B: ModuleBrand + 'ctx>(
        &'ctx self,
    ) -> impl ExactSizeIterator<Item = GlobalIfunc<'ctx, B, ReadOnly>>
    + DoubleEndedIterator
    + FusedIterator
    + 'ctx {
        let ids: Vec<ValueSlot> = self.ifuncs.borrow().clone();
        ids.into_iter().map(move |id| {
            let value_data = self.ctx.value_data(id);
            GlobalIfunc::from_parts_unchecked(id, ModuleRef::new(self), value_data.ty)
        })
    }

    pub fn ifunc_empty(&self) -> bool {
        self.ifuncs.borrow().is_empty()
    }

    pub fn global_empty(&self) -> bool {
        self.globals.borrow().is_empty()
    }
}

impl<'edit, 'ctx, B: ModuleBrand> Globals<'edit, 'ctx, B> {
    /// Look up a COMDAT, inserting it with [`SelectionKind::Any`] when absent.
    /// Mirrors `Module::getOrInsertComdat`.
    pub fn get_or_insert_comdat<Name: AsRef<str>>(
        self,
        name: Name,
    ) -> IrResult<ComdatRef<'ctx, B>> {
        self.comdat_entry(name.as_ref(), None)
    }

    /// Define a COMDAT or resolve a forward reference in one publication,
    /// as in `LLParser::parseComdat`.
    pub fn define_comdat<Name: AsRef<str>>(
        self,
        name: Name,
        kind: SelectionKind,
    ) -> IrResult<ComdatRef<'ctx, B>> {
        self.comdat_entry(name.as_ref(), Some(kind))
    }

    fn comdat_entry(self, name: &str, kind: Option<SelectionKind>) -> IrResult<ComdatRef<'ctx, B>> {
        let module = self.module();
        let core = module.module();
        if let Some(existing) = module.checked_comdat(name)? {
            if let Some(kind) = kind {
                self.set_comdat_selection_kind(existing, kind)?;
            }
            return Ok(existing);
        }
        let edit = self.publication_authority().begin_semantic_edit()?;
        let data = ComdatData::new(name.to_owned(), kind.unwrap_or_default());
        let id = ComdatId(core.comdats.push(data));
        core.comdat_by_name.write(&edit).insert(name.to_owned(), id);
        edit.complete();
        Ok(ComdatRef { module, id })
    }

    /// Update an existing COMDAT, as in `Comdat::setSelectionKind`.
    pub fn set_comdat_selection_kind(
        self,
        comdat: ComdatRef<'ctx, B>,
        kind: SelectionKind,
    ) -> IrResult<()> {
        let core = self.module().module();
        core.require_coherent()?;
        comdat.name_in(core.id())?;
        if comdat.selection_kind() != kind {
            let edit = self.publication_authority().begin_semantic_edit()?;
            comdat.data().selection_kind.set(&edit, kind);
            edit.complete();
        }
        Ok(())
    }

    /// Add a `global` whose type is derived from its `initializer`.
    ///
    /// The initializer is any [`IntoConstantValue`] — an existing constant
    /// handle or a Rust scalar literal (`add_global("marker", 0i32)`). The
    /// global's value type is the constant's type, so a creation-time type
    /// mismatch is unrepresentable.
    ///
    /// Returns the storable [`GlobalId`]; resolve it back into a borrowing
    /// [`GlobalVariable`] with [`Module::resolve`].
    pub fn add_global<N, C>(self, name: N, initializer: C) -> IrResult<GlobalId<B>>
    where
        N: Into<String>,
        C: IntoConstantValue<'ctx, B>,
    {
        let name = name.into();
        self.check_before_materialization(&name)?;
        let constant = initializer.into_constant(self.module())?;
        self.global_builder(name, constant.ty())
            .initializer(constant)
            .build()
    }

    /// Add a `constant` whose type is derived from its `initializer`.
    ///
    /// Like [`add_global`](Self::add_global) but marks the global as
    /// `constant` rather than mutable.
    pub fn add_global_constant<N, C>(self, name: N, initializer: C) -> IrResult<GlobalId<B>>
    where
        N: Into<String>,
        C: IntoConstantValue<'ctx, B>,
    {
        let name = name.into();
        self.check_before_materialization(&name)?;
        let constant = initializer.into_constant(self.module())?;
        self.global_builder(name, constant.ty())
            .constant()
            .initializer(constant)
            .build()
    }

    /// The global variable named `name`, or a new external declaration of
    /// `value_type` in the data layout's default globals address space.
    /// Mirrors `Module::getOrInsertGlobal(Name, Ty)`: a global that holds the
    /// name is returned as it is, whatever its type and address space.
    ///
    /// # Errors
    ///
    /// A `value_type` of another module is [`IrError::ForeignType`]. A
    /// function, alias or ifunc that holds the name is
    /// [`IrError::DuplicateGlobalName`], where upstream's new global would take
    /// a uniqued name.
    pub fn get_or_insert_global<T>(self, name: &str, value_type: T) -> IrResult<GlobalId<B>>
    where
        T: IrType<'ctx, B>,
    {
        // Boundary: the caller's type, admitted against this module whether or
        // not a global holds the name, so a foreign one is never answered.
        let module = self.module();
        let named = module.module().named_global(name)?;
        value_type.as_type().slot_in(module.id())?;
        match named {
            Some(id) => Ok(id),
            None => self.global_builder(name, value_type).build(),
        }
    }

    /// Add a global with no initializer, declared at `value_type`.
    ///
    /// For the declaration-only case where there is no initializer to
    /// derive the type from. Unlike [`add_external_global`](Self::add_external_global),
    /// this uses the module's default linkage. Accepts any [`IrType`] — a
    /// typed handle of any capability, admitted against this module at
    /// `build` — so it needn't be widened via `.as_type()`.
    pub fn add_global_uninitialized<N, T>(self, name: N, value_type: T) -> IrResult<GlobalId<B>>
    where
        N: Into<String>,
        T: IrType<'ctx, B>,
    {
        self.global_builder(name, value_type).build()
    }

    /// Declare an external global without an initializer.
    pub fn add_external_global<N, T>(self, name: N, value_type: T) -> IrResult<GlobalId<B>>
    where
        N: Into<String>,
        T: IrType<'ctx, B>,
    {
        self.global_builder(name, value_type)
            .linkage(Linkage::External)
            .build()
    }

    /// Prepare a global variable. The exclusive loan lasts through
    /// [`GlobalBuilder::build`] or until the builder is discarded.
    pub fn global_builder<N, T>(self, name: N, value_type: T) -> GlobalBuilder<'edit, 'ctx, B>
    where
        N: Into<String>,
        T: IrType<'ctx, B>,
    {
        GlobalBuilder::new(self, name, value_type)
    }

    /// Prepare an alias of a constant pointer. [`GlobalAliasBuilder::build`]
    /// checks the target before publishing a name or reverse use.
    pub fn alias_builder<T, C, Name>(
        self,
        name: Name,
        value_type: T,
        aliasee: C,
    ) -> GlobalAliasBuilder<'edit, 'ctx, B>
    where
        T: IrType<'ctx, B>,
        C: IsConstant<'ctx, B>,
        Name: Into<String>,
    {
        GlobalAliasBuilder::new(self, name, value_type, aliasee)
    }

    /// Prepare an indirect function. [`GlobalIfuncBuilder::build`] checks
    /// the resolver before publishing a name or reverse use.
    pub fn ifunc_builder<T, C, Name>(
        self,
        name: Name,
        value_type: T,
        resolver: C,
    ) -> GlobalIfuncBuilder<'edit, 'ctx, B>
    where
        T: IrType<'ctx, B>,
        C: IsConstant<'ctx, B>,
        Name: Into<String>,
    {
        GlobalIfuncBuilder::new(self, name, value_type, resolver)
    }
}

// The caller holds a declaration loan. The payload carries only types,
// constants and comdats already admitted against its module.
impl<B: ModuleBrand> Globals<'_, '_, B> {
    fn check_name(&self, name: &str) -> IrResult<()> {
        let core = self.module().core;
        core.require_coherent()?;
        ValueSymbolTable::validate_name(name)?;
        if !name.is_empty() && core.named_value(name).is_some() {
            return Err(IrError::DuplicateGlobalName {
                name: name.to_owned(),
            });
        }
        Ok(())
    }

    /// Reject a doomed declaration before creating constants or their
    /// operand uses. Installation checks again after caller conversions.
    pub(super) fn check_before_materialization(&self, name: &str) -> IrResult<()> {
        self.check_name(name)?;
        // A global string can intern an array with reverse uses before
        // installation reaches the ordinary publication guard.
        let core = self.module().core;
        core.require_no_assembly_observation()?;
        if core.edit_revision.get() == u64::MAX {
            return Err(IrError::EditRevisionExhausted);
        }
        Ok(())
    }

    pub(super) fn install_global_variable(
        self,
        name: String,
        data: GlobalVariableData,
    ) -> IrResult<GlobalId<B>> {
        let module = self.module();
        let address_space = data.address_space;
        let operand = data.initializer();
        let slot = self.install(
            name,
            address_space,
            ValueKindData::GlobalVariable(data),
            &module.core.globals,
            GlobalFieldKind::Initializer,
            operand,
        )?;
        Ok(GlobalId::from_raw(module.id(), slot))
    }

    pub(super) fn install_global_alias(
        self,
        name: String,
        data: GlobalAliasData,
    ) -> IrResult<GlobalAliasId<B>> {
        let module = self.module();
        let address_space = data.address_space;
        let operand = data.aliasee();
        let slot = self.install(
            name,
            address_space,
            ValueKindData::GlobalAlias(data),
            &module.core.aliases,
            GlobalFieldKind::Aliasee,
            Some(operand),
        )?;
        Ok(GlobalAliasId::from_raw(module.id(), slot))
    }

    pub(super) fn install_global_ifunc(
        self,
        name: String,
        data: GlobalIfuncData,
    ) -> IrResult<GlobalIfuncId<B>> {
        let module = self.module();
        let address_space = data.address_space;
        let operand = data.resolver();
        let slot = self.install(
            name,
            address_space,
            ValueKindData::GlobalIfunc(data),
            &module.core.ifuncs,
            GlobalFieldKind::IfuncResolver,
            Some(operand),
        )?;
        Ok(GlobalIfuncId::from_raw(module.id(), slot))
    }

    fn install(
        self,
        name: String,
        address_space: AddressSpace,
        kind: ValueKindData,
        list: &PublicationStorage<Vec<ValueSlot>>,
        field: GlobalFieldKind,
        operand: Option<ValueSlot>,
    ) -> IrResult<ValueSlot> {
        self.check_name(&name)?;
        let core = self.module().core;

        // As in the GlobalVariable, GlobalAlias and GlobalIFunc constructors,
        // register the operand before inserting the value into the module.
        // The fresh binding cannot collide after the check above.
        let edit = self.publication_authority().begin_semantic_edit()?;
        let slot = edit.push_value(ValueData {
            ty: core.ctx.ptr_type(address_space),
            name: PublicationStorage::new(None),
            debug_loc: None,
            kind,
            use_list: UseListStorage::new(),
        });
        edit.retarget_global_field_use(slot, field, None, operand);
        list.write(&edit).push(slot);
        core.bind_global_name(&edit, slot, &name);
        edit.complete();
        Ok(slot)
    }
}

impl<'ctx> ModuleCore {
    fn named_global<B: ModuleBrand>(&self, name: &str) -> IrResult<Option<GlobalId<B>>> {
        let Some((slot, ValueKindData::GlobalVariable(_))) = self.named_value_data(name)? else {
            return Ok(None);
        };
        Ok(Some(GlobalId::from_raw(self.id, slot)))
    }

    /// The global value named `name`, of any kind. Mirrors
    /// `Module::getNamedValue`, a `lookup` in the module's one symbol table.
    pub(crate) fn named_value(&self, name: &str) -> Option<ValueSlot> {
        self.symbol_table.lookup(name)
    }

    /// Admit a public lookup before consulting the symbol table, even on
    /// a miss. Only globals can occupy this table and they are never retired.
    /// The caller matches the kind as LLVM's `dyn_cast_or_null` does in
    /// `Module::getFunction`, `getNamedGlobal`, `getNamedAlias` and `getNamedIFunc`.
    fn named_value_data(&self, name: &str) -> IrResult<Option<(ValueSlot, &ValueKindData)>> {
        self.require_coherent()?;
        Ok(self
            .named_value(name)
            .map(|slot| (slot, &self.ctx.value_data(slot).kind)))
    }

    /// Bind a global whose caller refused duplicate names before allocation.
    pub(super) fn bind_global_name(
        &self,
        edit: &PendingSemanticEdit<'_>,
        id: ValueSlot,
        name: &str,
    ) {
        self.symbol_table.bind_fresh(edit, id, name);
    }

    /// LLVM uses a dot before a global's numeric suffix except on NVPTX.
    pub(super) fn prepare_global_name(&self, requested: &str) -> IrResult<PreparedLocalName<'_>> {
        Ok(self
            .symbol_table
            .prepare_name(requested, !self.targets_nvptx())?)
    }

    /// `M->getTargetTriple().isNVPTX()`. `Triple::isNVPTX` asks for the
    /// architecture `nvptx` or `nvptx64`; `Triple::Triple` parses the
    /// architecture from the first `-`-separated component, and `parseArch`
    /// matches those two spellings exactly. A module with no triple has an
    /// empty one, whose architecture is unknown.
    fn targets_nvptx(&self) -> bool {
        self.target_triple
            .borrow()
            .as_deref()
            .and_then(|triple| triple.split('-').next())
            .is_some_and(|arch| matches!(arch, "nvptx" | "nvptx64"))
    }

    // ---- DataLayout / target triple / module asm ----

    /// Borrow the parsed [`DataLayout`](crate::data_layout::DataLayout).
    /// Mirrors `Module::getDataLayout`. Returns the default (empty)
    /// layout when no directive has been set.
    pub fn data_layout(&self) -> core::cell::Ref<'_, DataLayout> {
        core::cell::Ref::map(self.data_layout.borrow(), |layout| &**layout)
    }

    /// The module's [`DataLayout`], shared: the same layout, and the same
    /// struct-layout cache, as [`Self::data_layout`] borrows, for a holder
    /// that outlives the borrow.
    pub(crate) fn data_layout_shared(&self) -> std::sync::Arc<DataLayout> {
        std::sync::Arc::clone(&self.data_layout.borrow())
    }

    /// `target triple = "..."` directive. Mirrors
    /// `Module::getTargetTriple` (post-Triple-class API: returns the
    /// stored string).
    pub fn target_triple(&self) -> Option<String> {
        self.target_triple.borrow().clone()
    }

    /// LLVM Triple::isAMDGPU tests the r600 and amdgcn architectures.
    pub(crate) fn is_amdgpu_target(&self) -> bool {
        let triple = self.target_triple.borrow();
        let arch = triple
            .as_deref()
            .and_then(|triple| triple.split('-').next());
        matches!(arch, Some("r600" | "amdgcn"))
    }

    /// Module-level inline assembly. Mirrors
    /// `Module::getModuleInlineAsm`.
    pub fn module_asm(&self) -> String {
        self.module_asm.borrow().clone()
    }

    pub fn attribute_groups(&self) -> Vec<(u32, AttributeStorage)> {
        self.attribute_groups.borrow().clone()
    }

    /// The attribute group numbered `id`, or `None` if no such group was
    /// registered. Scans from the back so a later registration wins, matching
    /// what a caller walking [`Self::attribute_groups`] in reverse would see —
    /// though [`LayoutToken::set_attribute_group`] replaces in place, so the ids are
    /// unique and the direction only matters as a tie-break that cannot fire.
    pub fn attribute_group(&self, id: u32) -> Option<AttributeStorage> {
        self.attribute_groups
            .borrow()
            .iter()
            .rev()
            .find_map(|(slot, storage)| (*slot == id).then(|| storage.clone()))
    }

    pub(super) fn merge_attribute_groups(&self, attributes: &mut AttributeStorage, groups: &[u32]) {
        let definitions = self.attribute_groups.borrow();
        for id in groups {
            if let Some((_, group)) = definitions.iter().find(|(slot, _)| slot == id) {
                attributes.merge_from(group);
            }
        }
    }

    // ---- Metadata ----
    //

    /// The metadata arena's boundary: compare `id`'s module tag against this
    /// module, then range-check the slot it names.
    ///
    /// A caller's [`MetadataId`] reaches a [`MetadataSlot`] only through the
    /// checked door `MetadataId::slot_in` (or `into_stored`) — the unchecked
    /// `slot_trusting_same_module` exists only on the storage brand — so the
    /// tag check cannot be skipped one level up.
    pub(super) fn metadata_slot_of<B>(&self, id: MetadataId<B>) -> IrResult<MetadataSlot>
    where
        B: ModuleBrand,
    {
        let slot = id.slot_in(self.id)?;
        let store = self.metadata.borrow();
        if store.get(slot).is_none() {
            return Err(IrError::UnknownMetadataSlot {
                index: slot.index(),
                len: store.len(),
            });
        }
        Ok(slot)
    }

    /// Look up a metadata node by id. `None` for a foreign id or one whose
    /// slot names nothing here — never another module's node.
    pub fn metadata_get<B>(&self, id: MetadataId<B>) -> Option<MetadataKind<B>>
    where
        B: ModuleBrand,
    {
        let slot = id.slot_in(self.id).ok()?;
        self.metadata
            .borrow()
            .get(slot)
            .map(MetadataKind::from_stored)
    }

    /// LLVM does not assign standalone `!N` slots to MDString operands.
    fn stored_metadata_count(&self) -> usize {
        self.metadata
            .borrow()
            .nodes()
            .iter()
            .filter(|node| !matches!(node, MetadataKind::String(_)))
            .count()
    }

    /// Crate-internal: borrow the metadata store.
    pub(super) fn metadata_store(&self) -> core::cell::Ref<'_, MetadataStore> {
        self.metadata.borrow()
    }

    /// Look up an existing named metadata node by name. Mirrors
    /// `Module::getNamedMetadata`.
    pub fn named_metadata(&self, name: &NamedMetadataName) -> Option<NamedMetadataId<StoredBrand>> {
        let nmd = self.named_metadata.borrow();
        let slot = nmd.iter().position(|node| node.name() == name)?;
        Some(NamedMetadataId::from_raw(self.id, NamedMetadataSlot(slot)))
    }

    /// Look up a named metadata node by id, cloning it out. `None` when `id`
    /// belongs to another module — never another module's node. A native id
    /// always resolves: the named-metadata list is append-only.
    pub fn named_metadata_get<B>(&self, id: NamedMetadataId<B>) -> Option<NamedMetadataNode<B>>
    where
        B: ModuleBrand,
    {
        let slot = id.slot_in(self.id).ok()?;
        let nmd = self.named_metadata.borrow();
        let node = nmd.get(slot.0).unwrap_or_else(|| {
            unreachable!("a stored NamedMetadataId always names a node in the append-only list")
        });
        Some(NamedMetadataNode::from_stored(node))
    }

    fn stored_named_metadata_count(&self) -> usize {
        self.named_metadata.borrow().len()
    }

    /// Crate-internal: borrow named metadata list for printing.
    pub(super) fn named_metadata_list(
        &self,
    ) -> core::cell::Ref<'_, Vec<NamedMetadataNode<StoredBrand>>> {
        self.named_metadata.borrow()
    }

    // ---- Module flags ----
    //
    // Flags have no storage of their own: they are the three-operand tuples
    // of the `llvm.module.flags` named metadata node, exactly as upstream
    // stores them, so the printer and the parse/print round trip are
    // untouched. Malformed tuples are skipped silently on this read path —
    // upstream's `Module::getModuleFlagsMetadata` reads them unchecked with
    // the comment "The verifier will catch errors"; the checking lives in
    // `Verifier::visit_module_flags`.

    /// The operand ids of the `llvm.module.flags` node, or an empty list
    /// when the node is absent.
    pub(super) fn module_flag_operands(&self) -> Vec<MetadataId<StoredBrand>> {
        let Some(id) = self.named_metadata(&NamedMetadataName::ModuleFlags) else {
            return Vec::new();
        };
        let nmd = self.named_metadata.borrow();
        let node = nmd
            .get(id.slot_trusting_same_module().0)
            .unwrap_or_else(|| {
                unreachable!("a stored NamedMetadataId always names a node in the append-only list")
            });
        node.operands().to_vec()
    }

    /// The value operand of the flag whose key string is `key`. Mirrors
    /// `Module::getModuleFlag` (`lib/IR/Module.cpp`), which walks the flag
    /// tuples comparing only the `!"key"` operand.
    pub(super) fn module_flag_value(&self, key: &str) -> Option<MetadataId<StoredBrand>> {
        let operands = self.module_flag_operands();
        let store = self.metadata.borrow();
        for op in operands {
            let Some([_, key_id, value_id]) = module_flag_tuple(&store, op) else {
                continue;
            };
            let Some(MetadataKind::String(s)) =
                resolve_metadata_ref(&store, key_id.slot_trusting_same_module())
                    .and_then(|slot| store.get(slot))
            else {
                continue;
            };
            if s.as_str() == key {
                return Some(value_id);
            }
        }
        None
    }

    /// Mirrors `Module::getSemanticInterposition` (`lib/IR/Module.cpp`). Upstream's
    /// two `cast`s assert on a flag that is no constant integer, which the verifier
    /// refuses. It parses, and on it this answers `false`, as for no flag.
    pub(super) fn semantic_interposition(&self) -> bool {
        self.module_flag_value(ModuleFlagKey::SemanticInterposition.key())
            .and_then(|flag| self.metadata_constant_int_value(flag))
            .is_some_and(|(_, value)| !value.is_zero())
    }

    fn module_flag<B: ModuleBrand>(&self, key: &ModuleFlagKey) -> Option<MetadataId<B>> {
        self.module_flag_value(key.key())
            .map(MetadataId::from_stored)
    }

    fn module_flags<B: ModuleBrand>(
        &self,
    ) -> impl ExactSizeIterator<Item = ModuleFlagEntry<B>> + DoubleEndedIterator + FusedIterator + use<B>
    {
        self.module_flags_stored()
            .into_iter()
            .map(ModuleFlagEntry::from_stored)
    }

    /// Decode every well-formed flag tuple. Mirrors
    /// `Module::getModuleFlagsMetadata(SmallVectorImpl<ModuleFlagEntry>&)`
    /// (`lib/IR/Module.cpp`).
    pub(super) fn module_flags_stored(&self) -> Vec<ModuleFlagEntry<StoredBrand>> {
        let operands = self.module_flag_operands();
        let store = self.metadata.borrow();
        let mut entries = Vec::new();
        for op in operands {
            let Some([behavior_id, key_id, value_id]) = module_flag_tuple(&store, op) else {
                continue;
            };
            let Some(behavior) =
                resolve_metadata_ref(&store, behavior_id.slot_trusting_same_module())
                    .and_then(|slot| metadata_constant_int(self, &store, slot))
                    .and_then(|(_, value)| {
                        ModuleFlagBehavior::from_raw(value.limited_value(u64::MAX))
                    })
            else {
                continue;
            };
            let Some(MetadataKind::String(key)) =
                resolve_metadata_ref(&store, key_id.slot_trusting_same_module())
                    .and_then(|slot| store.get(slot))
            else {
                continue;
            };
            entries.push(ModuleFlagEntry {
                behavior,
                key: ModuleFlagKey::from_key(key),
                value: value_id,
            });
        }
        entries
    }

    /// The operand ids of a metadata tuple, with [`MetadataKind::Ref`] links
    /// followed on the node itself. `None` when the node is not a tuple.
    /// Mirrors reading `MDNode::operands()` off a `dyn_cast<MDNode>`.
    pub(super) fn metadata_tuple_operands(
        &self,
        id: MetadataId<StoredBrand>,
    ) -> Option<Vec<MetadataId<StoredBrand>>> {
        let store = self.metadata.borrow();
        let slot = resolve_metadata_ref(&store, id.slot_trusting_same_module())?;
        let MetadataKind::Tuple { operands, .. } = store.get(slot)? else {
            return None;
        };
        Some(operands.clone())
    }

    /// The string behind a metadata operand, with [`MetadataKind::Ref`] links
    /// followed. `None` for anything that is not an `MDString` — the
    /// `dyn_cast_or_null<MDString>` shape.
    pub(super) fn metadata_string_value(&self, id: MetadataId<StoredBrand>) -> Option<String> {
        let store = self.metadata.borrow();
        let slot = resolve_metadata_ref(&store, id.slot_trusting_same_module())?;
        match store.get(slot)? {
            MetadataKind::String(s) => Some(s.clone()),
            _ => None,
        }
    }

    /// The bit width and value of a constant-integer metadata operand, with
    /// [`MetadataKind::Ref`] links followed. `None` for anything that is not
    /// a `ConstantInt` — the `mdconst::dyn_extract_or_null<ConstantInt>`
    /// shape.
    pub(super) fn metadata_constant_int_value(
        &self,
        id: MetadataId<StoredBrand>,
    ) -> Option<(u32, ApInt)> {
        let store = self.metadata.borrow();
        let slot = resolve_metadata_ref(&store, id.slot_trusting_same_module())?;
        // `metadata_constant_int` already established the type is an integer,
        // and built the `ApInt` at its width — so the width is the answer to
        // `Md->getValue()->getType() == Int8Ty` without a second type lookup.
        let (_, value) = metadata_constant_int(self, &store, slot)?;
        let bits = value.bit_width();
        Some((bits, value))
    }

    /// The global value behind a constant metadata operand, with
    /// [`MetadataKind::Ref`] links followed. `None` for anything that is not
    /// a `GlobalValue` — the `mdconst::dyn_extract_or_null<GlobalValue>`
    /// shape.
    ///
    /// The extra hop upstream does not have: llvmkit gives a global object its
    /// *value* type and interns a pointer-typed
    /// [`ConstantData::GlobalValueRef`] to stand for `@name` where a constant
    /// is wanted, so the operand names the wrapper and the answer is its
    /// referent.
    pub(super) fn metadata_constant_global_value(
        &self,
        id: MetadataId<StoredBrand>,
    ) -> Option<ValueSlot> {
        let store = self.metadata.borrow();
        let slot = resolve_metadata_ref(&store, id.slot_trusting_same_module())?;
        let MetadataKind::Constant(value_id) = store.get(slot)? else {
            return None;
        };
        match &self
            .context()
            .value_data(value_id.slot_trusting_same_module())
            .kind
        {
            ValueKindData::Constant(ConstantData::GlobalValueRef { value }) => Some(*value),
            _ => None,
        }
    }

    /// Module::setModuleFlag replaces the first matching key in place.
    fn module_flag_index(&self, key: &str) -> Option<usize> {
        let id = self.named_metadata(&NamedMetadataName::ModuleFlags)?;
        let named = self.named_metadata.borrow();
        let node = &named[id.slot_trusting_same_module().0];
        let store = self.metadata.borrow();
        node.operands().iter().position(|op| {
            matches!(
                module_flag_tuple(&store, *op).and_then(|[_, key_id, _]| {
                    resolve_metadata_ref(&store, key_id.slot_trusting_same_module())
                        .and_then(|slot| store.get(slot))
                }),
                Some(MetadataKind::String(s)) if s.as_str() == key
            )
        })
    }

    // ---- Comdats ----

    /// Crate-internal: borrow the underlying [`ComdatData`] by id.
    /// Mirrors `Module::comdat_at`.
    pub(super) fn comdat_at(&self, id: ComdatId) -> &ComdatData {
        self.comdats
            .get(id.0)
            .unwrap_or_else(|| unreachable!("ComdatId is always valid for the owning module"))
    }

    /// Iterate comdat refs in insertion order. Mirrors
    /// `Module::getComdatSymbolTable` (insertion-order traversal).
    /// The module's COMDATs in insertion order, at [`ReadOnly`].
    fn stored_comdats<B: ModuleBrand + 'ctx>(
        &'ctx self,
    ) -> impl ExactSizeIterator<Item = ComdatRef<'ctx, B, ReadOnly>>
    + DoubleEndedIterator
    + FusedIterator
    + 'ctx {
        let count = self.comdats.count();
        (0..count).map(move |i| ComdatRef {
            module: ModuleRef::new(self),
            id: ComdatId(i),
        })
    }
}

impl Module<DynBrand, Unverified> {
    /// Construct a fresh module under the **named** brand `B`.
    ///
    /// At most one live module may hold a given brand type. A second call for a
    /// brand whose module is still alive fails with [`BrandError::InUse`];
    /// once that module is dropped the brand is free again.
    ///
    /// ```
    /// use llvmkit_ir::{BrandError, Module};
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    /// struct LiftedBin;
    /// impl llvmkit_ir::ModuleBrand for LiftedBin {}
    ///
    /// let m = Module::branded::<LiftedBin, _>("lifted")?;
    /// assert!(matches!(
    ///     Module::branded::<LiftedBin, _>("again"),
    ///     Err(BrandError::InUse { .. })
    /// ));
    ///
    /// drop(m);
    /// let _reused = Module::branded::<LiftedBin, _>("again")?;
    /// # Ok::<(), BrandError>(())
    /// ```
    ///
    /// # Leaking
    ///
    /// The claim is released by the module's `Drop`. [`core::mem::forget`]ting
    /// a module (or leaking it any other way) therefore keeps the brand claimed
    /// for the rest of the process: leaking is an implicit
    /// [`branded_once`](Self::branded_once). There is deliberately no API to
    /// release a claim without dropping the module: one that existed would let
    /// a fresh module take a brand whose predecessor is still alive, so
    /// `'static` handles of two generations would share a single type.
    ///
    /// # Errors
    ///
    /// [`BrandError::InUse`] if a live module already holds `B`;
    /// [`BrandError::Retired`] if `B` was retired by
    /// [`branded_once`](Self::branded_once).
    /// [`BrandError::IdentityExhausted`] if the brand is free but no
    /// runtime module identities remain.
    pub fn branded<B, N>(name: N) -> Result<Module<B, Unverified>, BrandError>
    where
        B: ModuleBrand,
        N: Into<String>,
    {
        Self::registered::<B, N>(name, false)
    }

    /// Construct a fresh module under the named brand `B`, **retiring `B`
    /// permanently** when the module is dropped.
    ///
    /// Where [`branded`](Self::branded) frees the brand for reuse, this marks it
    /// dead: every later claim fails with [`BrandError::Retired`], forever.
    /// Use it when handles minted from the module may outlive it — a retired
    /// brand can never name a *successor* module, so a stale handle can never be
    /// replayed against fresh storage even if the runtime [`ModuleId`] check
    /// were bypassed.
    ///
    /// ```
    /// use llvmkit_ir::{BrandError, Module};
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    /// struct BuiltOnce;
    /// impl llvmkit_ir::ModuleBrand for BuiltOnce {}
    ///
    /// drop(Module::branded_once::<BuiltOnce, _>("once")?);
    /// assert!(matches!(
    ///     Module::branded_once::<BuiltOnce, _>("twice"),
    ///     Err(BrandError::Retired { .. })
    /// ));
    /// # Ok::<(), BrandError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`BrandError::InUse`] if a live module already holds `B`;
    /// [`BrandError::Retired`] if `B` has already been retired.
    /// [`BrandError::IdentityExhausted`] if the brand is free but no
    /// runtime module identities remain.
    pub fn branded_once<B, N>(name: N) -> Result<Module<B, Unverified>, BrandError>
    where
        B: ModuleBrand,
        N: Into<String>,
    {
        Self::registered::<B, N>(name, true)
    }

    /// Shared body of [`branded`](Self::branded) and
    /// [`branded_once`](Self::branded_once).
    ///
    /// The step order is load-bearing:
    ///
    /// 1. **user conversions first.** `name.into()` is arbitrary user code. If
    ///    it ran while the registry lock was held and re-entered `branded`, the
    ///    non-reentrant `Mutex` would deadlock. Running it here means the lock
    ///    is not yet taken.
    /// 2. Check the brand and reserve an identity only for a free brand.
    /// 3. Build storage outside the lock. If construction unwinds, the guard
    ///    releases the claim. Arm retirement only for a completed module.
    fn registered<B, N>(name: N, retire_on_drop: bool) -> Result<Module<B, Unverified>, BrandError>
    where
        B: ModuleBrand,
        N: Into<String>,
    {
        let name: String = name.into();
        let (mut registration, id) = BrandGuard::<B>::claim(&LAST_MODULE_ID)?;
        let core = Box::new(ModuleCore::new(name, id));
        registration.retire_on_drop = retire_on_drop;
        Ok(Module {
            core,
            registration: Some(registration),
            _brand: PhantomData,
            _state: PhantomData,
        })
    }

    /// Construct a fresh module under [`DynBrand`], the registry-exempt brand.
    ///
    /// Multiple modules may be live at once. Use this constructor when
    /// the number of modules is decided at run time.
    /// Distinct `DynBrand` modules share one static type, so handles are
    /// separated only by the runtime [`ModuleId`] tag.
    ///
    /// ```
    /// use llvmkit_ir::Module;
    ///
    /// let modules: Vec<_> = (0..4).map(|i| Module::dynamic(format!("m{i}")))
    ///     .collect::<Result<_, _>>()?;
    /// assert_eq!(modules.len(), 4);
    /// # Ok::<(), llvmkit_ir::ModuleIdExhausted>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ModuleIdExhausted`] if no runtime module identities remain.
    pub fn dynamic<N>(name: N) -> Result<Module<DynBrand, Unverified>, ModuleIdExhausted>
    where
        N: Into<String>,
    {
        let name: String = name.into();
        let id = ModuleId::fresh(&LAST_MODULE_ID)?;
        Ok(Module {
            core: Box::new(ModuleCore::new(name, id)),
            registration: None,
            _brand: PhantomData,
            _state: PhantomData,
        })
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, S> Module<B, S> {
    /// Borrow the owned storage. Lifetime-eliding on purpose: a `&'ctx self`
    /// caller gets `&'ctx ModuleCore` (the handle-minting path), a short-borrow
    /// caller gets a short one (`Display`, the state transitions).
    #[inline]
    fn core(&self) -> &ModuleCore {
        &self.core
    }

    /// Owning module's [`ModuleId`].
    #[inline]
    pub fn id(&self) -> ModuleId {
        self.core().id()
    }

    /// Module identifier.
    #[inline]
    pub fn name(&self) -> &str {
        self.core().name()
    }

    /// Whether the `"SemanticInterposition"` module flag is set. Mirrors
    /// `Module::getSemanticInterposition`.
    #[inline]
    pub fn semantic_interposition(&self) -> bool {
        self.core().semantic_interposition()
    }

    /// Read-only branded view.
    #[inline]
    pub fn as_view(&'ctx self) -> ModuleView<'ctx, B> {
        ModuleView::new(self.core())
    }

    /// Crate-internal borrow of the state-erased module storage.
    #[inline]
    pub(super) fn core_ref(&'ctx self) -> &'ctx ModuleCore {
        self.core()
    }

    /// Crate-internal state-erased module handle with this token's brand, at
    /// [`ReadOnly`] whatever the state: for reading. A reference that
    /// mutates is [`Self::capability_ref`] on an unverified module.
    #[inline]
    pub(super) fn module_ref(&'ctx self) -> ModuleRef<'ctx, B, ReadOnly> {
        ModuleRef::new(self.core())
    }

    /// Crate-internal: this module's reference at the capability its state
    /// grants — [`Mutable`] while unverified, [`ReadOnly`] once verified (D8).
    /// What [`Self::resolve`] and [`Self::try_view`] resolve against.
    #[inline]
    pub(super) fn capability_ref(&'ctx self) -> ModuleRef<'ctx, B, S::Capability>
    where
        S: ModuleState,
    {
        ModuleRef {
            core: self.core(),
            _brand: PhantomData,
            _capability: PhantomData,
        }
    }

    /// `source_filename = "..."` directive.
    #[inline]
    pub fn source_filename(&self) -> Option<std::sync::Arc<str>> {
        self.core().source_filename()
    }

    /// Immutable snapshot of the installed layout. It shares the struct-layout
    /// cache and remains valid after a writer replaces the module's layout.
    #[inline]
    pub fn data_layout(&self) -> std::sync::Arc<DataLayout> {
        self.core().data_layout_shared()
    }

    /// Target triple directive.
    #[inline]
    pub fn target_triple(&self) -> Option<String> {
        self.core().target_triple()
    }

    /// Module-level inline assembly.
    #[inline]
    pub fn module_asm(&self) -> String {
        self.core().module_asm()
    }

    /// Look up a function by name with this module token's brand,
    /// widened to [`Dyn`], returning its storable [`FunctionId`].
    ///
    /// Symmetric with [`Globals::add_function_dyn`]: a lookup
    /// hands back the same currency a declaration does. Reach the borrowing
    /// [`FunctionValue`] with [`resolve`](Self::resolve) when you need one.
    ///
    /// The id borrows nothing, so this takes `&self` rather than `&'ctx self` —
    /// a lookup can be interleaved with other borrows of the module.
    /// An interrupted symbol table yields [`None`].
    pub fn function_dyn(&self, name: &str) -> Option<FunctionId<Dyn, B>> {
        let core = self.core();
        let Some((slot, ValueKindData::Function(_))) = core.named_value_data(name).ok()? else {
            return None;
        };
        Some(FunctionId::from_raw(core.id, slot))
    }

    /// Look up a function by name and narrow to a specific return marker,
    /// returning its storable [`FunctionId`].
    ///
    /// Symmetric with the `add_*` family. The marker check is unchanged: a
    /// signature that does not match `R` is
    /// [`IrError::ReturnTypeMismatch`]. An interrupted symbol table returns
    /// [`IrError::MutationInterrupted`], including when the name is absent.
    pub fn function<R>(&self, name: &str) -> IrResult<Option<FunctionId<R, B>>>
    where
        R: ReturnMarker,
    {
        let core = self.core();
        let Some((slot, ValueKindData::Function(f))) = core.named_value_data(name)? else {
            return Ok(None);
        };
        let signature = FunctionType::new(f.signature, ModuleRef::<B, ReadOnly>::new(core));
        super::function::require_return_marker::<R, _>(signature.return_type())?;
        Ok(Some(FunctionId::from_raw(core.id, slot)))
    }

    /// Verify the module's structural invariants without consuming it.
    pub fn verify_borrowed(&self) -> IrResult<()> {
        verify_module(self.core())
    }

    /// Resolve a storable value id (from [`Value::id`](crate::Value::id)
    /// and its per-kind siblings) back into its borrowing handle — the
    /// resolution boundary for the 0.0.4 id family.
    ///
    /// This is the module-tag choke point: the id's tag is compared against
    /// this module's [`ModuleId`] *before* the arena is touched, so an id
    /// minted in a different module can never mis-resolve against an in-range
    /// slot here. The kind of handle returned is chosen by the id type (e.g.
    /// an [`IntValueId<W>`](crate::IntValueId) yields an
    /// [`IntValue<W>`](crate::IntValue), a [`BlockId`](crate::BlockId) yields a
    /// copyable [`BasicBlockLabel`](crate::BasicBlockLabel)).
    ///
    /// Works on both [`Unverified`] and [`Verified`] modules, and the handle
    /// carries the capability the module's state grants (D8): an unverified
    /// module mints [`Mutable`] handles, a verified one [`ReadOnly`] handles.
    ///
    /// An owner mismatch, erased slot or interrupted write is an error. Success
    /// establishes a live identity in this owner. An instruction may still
    /// be detached or unavailable at a particular insertion point.
    #[inline]
    pub fn resolve<I>(&'ctx self, id: I) -> IrResult<I::View<S::Capability>>
    where
        I: ViewIn<'ctx, B>,
        S: ModuleState,
    {
        id.resolve_checked(self.capability_ref())
    }

    /// A presence-only lookup. Use [`resolve`](Self::resolve) for admission errors.
    #[inline]
    pub fn try_view<I>(&'ctx self, id: I) -> Option<I::View<S::Capability>>
    where
        I: ViewIn<'ctx, B>,
        S: ModuleState,
    {
        self.resolve(id).ok()
    }

    // ---- By-name lookups ----
    //
    // State-generic since cycle E. These return either a capability-free
    // `Copy + Send` id or, for comdats, a handle at the capability the
    // module's state grants — `ReadOnly` once verified, so nothing that can
    // mutate a verified module — so restricting them to `Module<B, Unverified>`
    // bought no safety and left a verified module with no O(1) route to a
    // symbol at all: the only alternative was a linear scan of
    // `as_view().globals()` comparing names. `function` / `function_dyn`
    // already lived here.

    /// Look up a global variable by name, returning its storable
    /// [`GlobalId`].
    ///
    /// Symmetric with [`Globals::add_global`] and the rest of the
    /// `add_global_*` family: a lookup hands back the same currency a
    /// declaration does. Reach the borrowing [`GlobalVariable`] with
    /// [`resolve`](Self::resolve).
    ///
    /// The id borrows nothing, so this takes `&self`.
    /// An interrupted symbol table yields [`None`].
    pub fn global(&self, name: &str) -> Option<GlobalId<B>> {
        self.core().named_global(name).ok().flatten()
    }

    /// Look up a global alias by name, returning its storable
    /// [`GlobalAliasId`]. Symmetric with
    /// [`Globals::alias_builder`]'s `build()`.
    /// An interrupted symbol table yields [`None`].
    pub fn alias(&self, name: &str) -> Option<GlobalAliasId<B>> {
        let core = self.core();
        let Some((slot, ValueKindData::GlobalAlias(_))) = core.named_value_data(name).ok()? else {
            return None;
        };
        Some(GlobalAliasId::from_raw(core.id, slot))
    }

    /// Look up an ifunc by name, returning its storable [`GlobalIfuncId`].
    /// Symmetric with [`Globals::ifunc_builder`]'s `build()`.
    /// An interrupted symbol table yields [`None`].
    pub fn ifunc(&self, name: &str) -> Option<GlobalIfuncId<B>> {
        let core = self.core();
        let Some((slot, ValueKindData::GlobalIfunc(_))) = core.named_value_data(name).ok()? else {
            return None;
        };
        Some(GlobalIfuncId::from_raw(core.id, slot))
    }

    /// Look up a comdat by name. An interrupted table yields [`None`].
    ///
    /// Deliberately **not** part of the `get_* -> Option<Id>` symmetry the rest
    /// of the lookups follow. A comdat is not a `Value`: it lives in its own
    /// table, and [`ComdatId`] is an arena index carrying neither a
    /// [`ModuleId`] tag nor a brand, so it is not a member of the 0.0.4 id
    /// family and [`resolve`](Self::resolve) cannot resolve it. Returning it here
    /// would hand back something strictly *weaker* than the handle — untagged,
    /// unbranded, and unresolvable — so the handle stays.
    ///
    /// The handle carries the capability the module's state grants (D8): a
    /// verified module's comdat is [`ReadOnly`], so its selection kind cannot
    /// be changed.
    pub fn comdat(&'ctx self, name: &str) -> Option<ComdatRef<'ctx, B, S::Capability>>
    where
        S: ModuleState,
    {
        self.capability_ref().comdat(name)
    }
}

impl<'ctx, B: ModuleBrand> crate::ConstantWriter<'_, 'ctx, B> {
    /// Publish one distinct sentinel for a forward operand reference.
    /// Resolve it through [`ForwardRefValue::replace_all_uses_with`].
    pub fn forward_ref_value_placeholder(
        self,
        ty: Type<'ctx, B, impl Capability>,
    ) -> IrResult<ForwardRefValue<'ctx, B>> {
        self.module()?
            .forward_ref_value_placeholder(self.publication_authority(), ty)
    }

    pub fn constant_expr<Operands, Indices, Mask>(
        self,
        result_ty: Type<'ctx, B, impl Capability>,
        opcode: ConstantExprOpcode,
        operands: Operands,
        indices: Indices,
        mask: Mask,
        flags: ConstantExprFlags,
    ) -> IrResult<Constant<'ctx, B>>
    where
        Operands: IntoIterator<Item = Value<'ctx, B>>,
        Indices: IntoIterator<Item = u32>,
        Mask: IntoIterator<Item = i32>,
    {
        let (owner, publication) = self.admit_user()?;
        owner
            .expressions(publication)
            .create(result_ty, opcode, operands, indices, mask, flags)
    }

    pub fn constant_expr_with_options<Operands, Indices, Mask>(
        self,
        result_ty: Type<'ctx, B, impl Capability>,
        opcode: ConstantExprOpcode,
        operands: Operands,
        indices: Indices,
        mask: Mask,
        options: ConstantExprOptions<'ctx, B>,
    ) -> IrResult<Constant<'ctx, B>>
    where
        Operands: IntoIterator<Item = Value<'ctx, B>>,
        Indices: IntoIterator<Item = u32>,
        Mask: IntoIterator<Item = i32>,
    {
        let (owner, publication) = self.admit_user()?;
        owner
            .expressions(publication)
            .create_with_options(result_ty, opcode, operands, indices, mask, options)
    }

    /// `blockaddress(@function, %block)`, with the function and the block each
    /// at either capability: naming them is not mutating them.
    pub fn block_address<R, S, C, C2>(
        self,
        function: FunctionValue<'ctx, R, B, C>,
        block: &BasicBlock<'ctx, R, S, B, BlockParamsDyn, C2>,
    ) -> IrResult<Constant<'ctx, B>>
    where
        R: crate::ReturnMarker,
        S: crate::BlockTerminationState,
        C: Capability,
        C2: Capability,
    {
        let (owner, publication) = self.admit_user()?;
        owner.block_address(publication, function, block)
    }

    /// `dso_local_equivalent @function`, with the function at either
    /// capability.
    pub fn dso_local_equivalent<C: Capability>(
        self,
        function: FunctionValue<'ctx, Dyn, B, C>,
    ) -> IrResult<Constant<'ctx, B>> {
        let (owner, publication) = self.admit_user()?;
        owner.dso_local_equivalent(publication, function)
    }

    pub fn dso_local_equivalent_global(
        self,
        global: Constant<'ctx, B>,
    ) -> IrResult<Constant<'ctx, B>> {
        let (owner, publication) = self.admit_user()?;
        owner.dso_local_equivalent_global(publication, global)
    }

    /// `no_cfi @function`, with the function at either capability.
    pub fn no_cfi<C: Capability>(
        self,
        function: FunctionValue<'ctx, Dyn, B, C>,
    ) -> IrResult<Constant<'ctx, B>> {
        let (owner, publication) = self.admit_user()?;
        owner.no_cfi(publication, function)
    }

    pub fn no_cfi_global(self, global: Constant<'ctx, B>) -> IrResult<Constant<'ctx, B>> {
        let (owner, publication) = self.admit_user()?;
        owner.no_cfi_global(publication, global)
    }

    pub fn ptr_auth<Pointer, Key, Discriminator, AddrDiscriminator, DeactivationSymbol>(
        self,
        pointer: Pointer,
        key: Key,
        discriminator: Discriminator,
        addr_discriminator: AddrDiscriminator,
        deactivation_symbol: DeactivationSymbol,
    ) -> IrResult<Constant<'ctx, B>>
    where
        Pointer: IsConstant<'ctx, B>,
        Key: IsConstant<'ctx, B>,
        Discriminator: IsConstant<'ctx, B>,
        AddrDiscriminator: IsConstant<'ctx, B>,
        DeactivationSymbol: IsConstant<'ctx, B>,
    {
        let (owner, publication) = self.admit_user()?;
        owner.ptr_auth(
            publication,
            pointer,
            key,
            discriminator,
            addr_discriminator,
            deactivation_symbol,
        )
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Module<B, Unverified> {
    /// Snapshot global membership in declaration order. An interrupted
    /// owner returns [`IrError::MutationInterrupted`]. Earlier snapshots
    /// retain their membership. Initializers are read from the live module.
    pub fn globals(
        &'ctx self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = GlobalVariable<'ctx, B>>
        + DoubleEndedIterator
        + FusedIterator
        + 'ctx,
    > {
        self.capability_ref().checked_globals()
    }

    /// Allocate the next per-module [`crate::ssa_builder::SsaBuilderId`].
    #[inline]
    pub(crate) fn next_ssa_builder_id(&'ctx self) -> IrResult<u64> {
        self.core().next_ssa_builder_id()
    }

    pub fn token_none(&'ctx self) -> Constant<'ctx, B> {
        self.capability_ref().token_none()
    }

    pub fn target_ext_none(
        &'ctx self,
        ty: Type<'ctx, B, impl Capability>,
    ) -> IrResult<Constant<'ctx, B>> {
        self.capability_ref().target_ext_none(ty)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Module<B, Unverified> {
    /// `ty` admitted into this module and re-minted at [`Mutable`], the
    /// capability this unverified module grants — whatever capability `ty`
    /// was reached at: one read through [`Self::as_view`] or a read-only pass
    /// context is [`ReadOnly`]. Interning a type is preservation-neutral, so
    /// the module's own authority is all the re-mint needs (R12); the type
    /// twin of [`Self::resolve`]. The builders admit their type operands this
    /// way themselves; this is for an entry that takes a `Mutable` type, such
    /// as the asm parser's `parse_constant_value`.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignType`] if another module minted `ty`.
    #[inline]
    pub fn admit_type(&'ctx self, ty: Type<'ctx, B, impl Capability>) -> IrResult<Type<'ctx, B>> {
        ty.admitted_at(self.capability_ref())
    }

    /// `void`.
    #[inline]
    pub fn void_type(&'ctx self) -> VoidType<'ctx, B> {
        self.capability_ref().void_type()
    }

    /// `label`.
    #[inline]
    pub fn label_type(&'ctx self) -> LabelType<'ctx, B> {
        self.capability_ref().label_type()
    }

    /// `metadata`.
    #[inline]
    pub fn metadata_type(&'ctx self) -> MetadataType<'ctx, B> {
        self.capability_ref().metadata_type()
    }

    /// `token`.
    #[inline]
    pub fn token_type(&'ctx self) -> TokenType<'ctx, B> {
        self.capability_ref().token_type()
    }

    /// `half`.
    #[inline]
    pub fn half_type(&'ctx self) -> FloatType<'ctx, Half, B> {
        self.capability_ref().half_type()
    }

    /// `bfloat`.
    #[inline]
    pub fn bfloat_type(&'ctx self) -> FloatType<'ctx, Bfloat, B> {
        self.capability_ref().bfloat_type()
    }

    /// `float` (32-bit IEEE 754).
    #[inline]
    pub fn f32_type(&'ctx self) -> FloatType<'ctx, f32, B> {
        self.capability_ref().f32_type()
    }

    /// `double` (64-bit IEEE 754).
    #[inline]
    pub fn f64_type(&'ctx self) -> FloatType<'ctx, f64, B> {
        self.capability_ref().f64_type()
    }

    /// `fp128`.
    #[inline]
    pub fn fp128_type(&'ctx self) -> FloatType<'ctx, Fp128, B> {
        self.capability_ref().fp128_type()
    }

    /// `x86_fp80`.
    #[inline]
    pub fn x86_fp80_type(&'ctx self) -> FloatType<'ctx, X86Fp80, B> {
        self.capability_ref().x86_fp80_type()
    }

    /// `ppc_fp128`.
    #[inline]
    pub fn ppc_fp128_type(&'ctx self) -> FloatType<'ctx, PpcFp128, B> {
        self.capability_ref().ppc_fp128_type()
    }

    /// `x86_amx`.
    #[inline]
    pub fn x86_amx_type(&'ctx self) -> Type<'ctx, B> {
        self.capability_ref().x86_amx_type()
    }

    /// `exnref`.
    #[inline]
    pub fn wasm_exnref_type(&'ctx self) -> Type<'ctx, B> {
        self.capability_ref().wasm_exnref_type()
    }

    /// `i1`.
    #[inline]
    pub fn bool_type(&'ctx self) -> IntType<'ctx, bool, B> {
        self.capability_ref().bool_type()
    }

    /// Alias for [`Self::bool_type`].
    #[inline]
    pub fn i1_type(&'ctx self) -> IntType<'ctx, bool, B> {
        self.bool_type()
    }

    #[inline]
    pub fn i8_type(&'ctx self) -> IntType<'ctx, i8, B> {
        self.capability_ref().i8_type()
    }

    #[inline]
    pub fn i16_type(&'ctx self) -> IntType<'ctx, i16, B> {
        self.capability_ref().i16_type()
    }

    #[inline]
    pub fn i32_type(&'ctx self) -> IntType<'ctx, i32, B> {
        self.capability_ref().i32_type()
    }

    #[inline]
    pub fn i64_type(&'ctx self) -> IntType<'ctx, i64, B> {
        self.capability_ref().i64_type()
    }

    #[inline]
    pub fn i128_type(&'ctx self) -> IntType<'ctx, i128, B> {
        self.capability_ref().i128_type()
    }

    pub fn custom_width_int_type(&'ctx self, bits: u32) -> IrResult<IntType<'ctx, IntDyn, B>> {
        self.capability_ref().custom_width_int_type(bits)
    }

    pub fn int_type_n<const N: u32>(&'ctx self) -> IntType<'ctx, Width<N>, B> {
        self.capability_ref().int_type_n::<N>()
    }

    /// Opaque pointer in address space `addr_space` (`0` = default). The space
    /// is a run-time number, so the type is marked [`SpaceDyn`](crate::SpaceDyn);
    /// [`ptr_type_in`](Self::ptr_type_in) names a static one.
    pub fn ptr_type(&'ctx self, addr_space: AddressSpace) -> PointerType<'ctx, crate::SpaceDyn, B> {
        self.capability_ref().ptr_type(addr_space)
    }

    /// Opaque pointer in address space `N`, marked [`Space<N>`](crate::Space).
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// assert_eq!(m.ptr_type_in::<0>().to_string(), "ptr");
    /// ```
    pub fn ptr_type_in<const N: u32>(&'ctx self) -> PointerType<'ctx, crate::Space<N>, B> {
        self.capability_ref().ptr_type_in::<N>()
    }

    /// Typed pointer `typedptr(<pointee>, <addrspace>)` — an analysis-only
    /// type; see [`ModuleView::typed_pointer_type`].
    ///
    /// # Errors
    ///
    /// As [`ModuleView::typed_pointer_type`]: an invalid pointee
    /// ([`IrError::InvalidTypeComponent`]) or one of another module
    /// ([`IrError::ForeignType`]).
    ///
    /// ```
    /// # use llvmkit_ir::{AddressSpace, Module};
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let space = AddressSpace::DEFAULT;
    /// assert_eq!(m.typed_pointer_type(m.i32_type(), space)?.to_string(), "typedptr(i32, 0)");
    /// assert!(m.typed_pointer_type(m.void_type(), space).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    pub fn typed_pointer_type<T>(
        &'ctx self,
        pointee: T,
        addr_space: AddressSpace,
    ) -> IrResult<TypedPointerType<'ctx, B>>
    where
        T: IrType<'ctx, B>,
    {
        self.capability_ref()
            .typed_pointer_type(pointee, addr_space)
    }

    /// `[len x elem]` array, checked. Mirrors `ArrayType::get`.
    ///
    /// Refuses an `elem` from another module ([`IrError::ForeignType`]) and
    /// one `ArrayType::isValidElementType` rejects — `void`, `label`,
    /// `metadata`, a function type, `token` or `x86_amx`
    /// ([`IrError::InvalidTypeComponent`]). A zero `len` is allowed, as in
    /// LLVM. For a typed handle, [`ArrayType::of`] is the route that cannot
    /// fail.
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// assert!(m.array_type(m.label_type(), 2).is_err()); // [2 x label]
    /// assert!(m.array_type(m.i32_type(), 2).is_ok());
    /// ```
    pub fn array_type<T>(
        &'ctx self,
        elem: T,
        len: u64,
    ) -> IrResult<ArrayType<'ctx, ElemDyn, ArrLenDyn, B>>
    where
        T: IrType<'ctx, B>,
    {
        self.capability_ref().array_type(elem, len)
    }

    /// Const-generic typed array `[N x E]`. The element marker `E` projects
    /// the scalar element type and `N` pins the element count, yielding a
    /// statically typed [`ArrayType<'ctx, E, ArrLen<N>, B>`]. Unlike
    /// [`vector_type_n`](Self::vector_type_n), `N == 0` is **not** rejected:
    /// LLVM permits zero-length arrays `[0 x T]`. Mirrors `Type::getIntNTy`
    /// + `ArrayType::get`.
    pub fn array_type_n<E, const N: usize>(&'ctx self) -> ArrayType<'ctx, E, ArrLen<N>, B>
    where
        E: StaticVecElem<'ctx, B>,
    {
        self.capability_ref().array_type_n::<E, N>()
    }

    /// Fixed `<lanes x elem>` vector, checked. Mirrors `FixedVectorType::get`.
    ///
    /// Refuses an `elem` from another module ([`IrError::ForeignType`]) and
    /// one `VectorType::isValidElementType` rejects — anything but an
    /// integer, a float, a pointer, or a target type that declares
    /// `CanBeVectorElement` ([`IrError::InvalidTypeComponent`]). A zero lane
    /// count is unspellable: `lanes` is a [`NonZeroU32`]. For a typed
    /// integer, float or pointer handle, [`VectorType::of`] is the route that
    /// cannot fail.
    ///
    /// ```
    /// # use llvmkit_ir::{Module, lanes};
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let array = m.array_type_n::<i32, 2>();
    /// assert!(m.vector_type(array, lanes::<4>()).is_err()); // <4 x [2 x i32]>
    /// assert!(m.vector_type(m.i32_type(), lanes::<4>()).is_ok());
    /// ```
    pub fn vector_type<T>(
        &'ctx self,
        elem: T,
        lanes: NonZeroU32,
    ) -> IrResult<VectorType<'ctx, ElemDyn, LenDyn, B>>
    where
        T: IrType<'ctx, B>,
    {
        self.capability_ref().vector_type(elem, lanes)
    }

    /// Scalable `<vscale x min_lanes x elem>` vector, checked. Mirrors
    /// `ScalableVectorType::get`.
    ///
    /// Refuses what [`Self::vector_type`] refuses, for the same reasons;
    /// [`VectorType::scalable_of`] is the route that cannot fail.
    ///
    /// ```
    /// # use llvmkit_ir::{Module, lanes};
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// assert!(m.scalable_vector_type(m.void_type(), lanes::<4>()).is_err());
    /// assert!(m.scalable_vector_type(m.f32_type(), lanes::<4>()).is_ok());
    /// ```
    pub fn scalable_vector_type<T>(
        &'ctx self,
        elem: T,
        min_lanes: NonZeroU32,
    ) -> IrResult<VectorType<'ctx, ElemDyn, LenDyn, B>>
    where
        T: IrType<'ctx, B>,
    {
        self.capability_ref().scalable_vector_type(elem, min_lanes)
    }

    /// Const-generic typed vector `<N x E>`. The element marker `E`
    /// projects the scalar element type and `N` pins the lane count,
    /// yielding a statically typed [`VectorType<'ctx, E, Len<N>, B>`].
    /// `const`-evaluated at monomorphisation: `N == 0` is a compile error.
    /// Mirrors `Type::getIntNTy` + `VectorType::get`.
    pub fn vector_type_n<E, const N: u32>(&'ctx self) -> VectorType<'ctx, E, Len<N>, B>
    where
        E: StaticVecElem<'ctx, B>,
    {
        self.capability_ref().vector_type_n::<E, N>()
    }

    /// Literal (unnamed) struct type `{ .. }`.
    ///
    /// # Errors
    ///
    /// Refuses an element that cannot live in a struct — `void`, `label`,
    /// `metadata`, a function type or `token` — with
    /// [`IrError::InvalidTypeComponent`], and a type from another module with
    /// [`IrError::ForeignType`].
    ///
    /// **Stricter than LLVM's C++ API.** `StructType::get` accepts those
    /// elements; `LLParser::parseStructBody` rejects them (`invalid element
    /// type for struct`), so a module built that way prints text no parser —
    /// llvmkit's or LLVM's — reads back. `Verifier.cpp`'s header states the
    /// rule ("It should be illegal to put a label into any other type (like a
    /// structure)"), and MLIR's `LLVMStructType::verifyInvariants` enforces it at
    /// construction; llvmkit does the same. See `docs/divergences.md`.
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// assert!(m.struct_type([m.label_type()]).is_err());
    /// assert!(m.struct_type([m.i32_type()]).is_ok());
    /// ```
    pub fn struct_type<I, T>(
        &'ctx self,
        elements: I,
    ) -> IrResult<StructType<'ctx, StructBodyDyn, B>>
    where
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
    {
        self.capability_ref().literal_struct_type(elements, false)
    }

    /// Packed literal struct type `<{ .. }>`.
    ///
    /// # Errors
    ///
    /// Refuses an element that cannot live in a struct — `void`, `label`,
    /// `metadata`, a function type or `token` — with
    /// [`IrError::InvalidTypeComponent`], and a type from another module with
    /// [`IrError::ForeignType`].
    ///
    /// **Stricter than LLVM's C++ API.** `StructType::get` accepts those
    /// elements; `LLParser::parseStructBody` rejects them (`invalid element
    /// type for struct`), so a module built that way prints text no parser —
    /// llvmkit's or LLVM's — reads back. `Verifier.cpp`'s header states the
    /// rule ("It should be illegal to put a label into any other type (like a
    /// structure)"), and MLIR's `LLVMStructType::verifyInvariants` enforces it at
    /// construction; llvmkit does the same. See `docs/divergences.md`.
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// assert!(m.packed_struct_type([m.label_type()]).is_err());
    /// assert!(m.packed_struct_type([m.i32_type()]).is_ok());
    /// ```
    pub fn packed_struct_type<I, T>(
        &'ctx self,
        elements: I,
    ) -> IrResult<StructType<'ctx, StructBodyDyn, B>>
    where
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
    {
        self.capability_ref().literal_struct_type(elements, true)
    }

    /// Look up an existing identified struct type by name. Delegates to
    /// [`ModuleView::named_struct`].
    pub fn named_struct(&'ctx self, name: &str) -> Option<StructType<'ctx, StructBodyDyn, B>> {
        self.capability_ref().named_struct(name)
    }

    /// Function type `ret (params...)`.
    ///
    /// # Errors
    ///
    /// As [`ModuleView::function_type`]: an invalid result or parameter
    /// ([`IrError::InvalidTypeComponent`]), or a component of another module
    /// ([`IrError::ForeignType`]).
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let ty = m.function_type(m.void_type(), [m.i32_type(), m.i32_type()])?;
    /// assert_eq!(ty.to_string(), "void (i32, i32)");
    /// assert!(m.function_type(m.i32_type(), [m.void_type()]).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    pub fn function_type<I, R, T>(
        &'ctx self,
        return_type: R,
        parameters: I,
    ) -> IrResult<FunctionType<'ctx, B>>
    where
        I: IntoIterator<Item = T>,
        R: IrType<'ctx, B>,
        T: IrType<'ctx, B>,
    {
        self.capability_ref()
            .raw_function_type(return_type, parameters, false)
    }

    /// Variadic function type `ret (params..., ...)`.
    ///
    /// # Errors
    ///
    /// As [`function_type`](Self::function_type).
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// let ty = m.variadic_function_type(m.i32_type(), [m.ptr_type_in::<0>()])?;
    /// assert_eq!(ty.to_string(), "i32 (ptr, ...)");
    /// assert!(m.variadic_function_type(m.i32_type(), [m.label_type()]).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    pub fn variadic_function_type<I, R, T>(
        &'ctx self,
        return_type: R,
        parameters: I,
    ) -> IrResult<FunctionType<'ctx, B>>
    where
        I: IntoIterator<Item = T>,
        R: IrType<'ctx, B>,
        T: IrType<'ctx, B>,
    {
        self.capability_ref()
            .raw_function_type(return_type, parameters, true)
    }

    /// A function type with no parameters. Avoids the empty-iterator
    /// inference cliff of [`function_type`](Self::function_type); see
    /// [`ModuleView::function_type_no_parameters`].
    ///
    /// # Errors
    ///
    /// An invalid result ([`IrError::InvalidTypeComponent`]) or one of
    /// another module ([`IrError::ForeignType`]).
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// assert_eq!(m.function_type_no_parameters(m.i64_type())?.to_string(), "i64 ()");
    /// assert!(m.function_type_no_parameters(m.label_type()).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    pub fn function_type_no_parameters<R>(
        &'ctx self,
        return_type: R,
    ) -> IrResult<FunctionType<'ctx, B>>
    where
        R: IrType<'ctx, B>,
    {
        self.capability_ref().raw_function_type(
            return_type,
            core::iter::empty::<Type<'ctx, B>>(),
            false,
        )
    }

    /// Variadic sibling of
    /// [`function_type_no_parameters`](Self::function_type_no_parameters).
    ///
    /// # Errors
    ///
    /// As [`function_type_no_parameters`](Self::function_type_no_parameters).
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// assert_eq!(m.variadic_function_type_no_parameters(m.void_type())?.to_string(), "void (...)");
    /// assert!(m.variadic_function_type_no_parameters(m.metadata_type()).is_err());
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    pub fn variadic_function_type_no_parameters<R>(
        &'ctx self,
        return_type: R,
    ) -> IrResult<FunctionType<'ctx, B>>
    where
        R: IrType<'ctx, B>,
    {
        self.capability_ref().raw_function_type(
            return_type,
            core::iter::empty::<Type<'ctx, B>>(),
            true,
        )
    }

    /// Target extension type `target("name", type_params..., int_params...)`.
    ///
    /// # Errors
    ///
    /// As [`ModuleView::target_ext_type`]: parameter counts the type's rule
    /// forbids ([`IrError::TargetExtTypeParameters`]) or a type parameter of
    /// another module ([`IrError::ForeignType`]).
    ///
    /// ```
    /// # use llvmkit_ir::{IrError, Module, TargetExtParameterRule};
    /// let m = Module::dynamic("doc").expect("available module identity");
    /// assert_eq!(
    ///     m.target_ext_type("amdgcn.named.barrier", [m.i32_type()], [0]).map(|_| ()),
    ///     Err(IrError::TargetExtTypeParameters { rule: TargetExtParameterRule::AmdgcnNamedBarrier })
    /// );
    /// assert!(m.target_ext_type("amdgcn.named.barrier", Vec::<llvmkit_ir::Type<'_, _>>::new(), [0]).is_ok());
    /// ```
    pub fn target_ext_type<Name, I, T, J>(
        &'ctx self,
        name: Name,
        type_params: I,
        int_params: J,
    ) -> IrResult<TargetExtType<'ctx, B>>
    where
        Name: Into<String>,
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
        J: IntoIterator<Item = u32>,
    {
        self.capability_ref()
            .target_ext_type(name, type_params, int_params)
    }

    pub fn intrinsic_descriptor_from_signature(
        &'ctx self,
        name: &str,
        fn_ty: FunctionType<'ctx, B, impl Capability>,
    ) -> IrResult<IntrinsicDescriptor<'ctx, B>> {
        self.capability_ref()
            .intrinsic_descriptor_from_signature(name, fn_ty)
    }

    /// Check whether the module has no aliases. Refuses an interrupted owner.
    pub fn alias_empty(&'ctx self) -> IrResult<bool> {
        self.core().require_coherent()?;
        Ok(self.core().alias_empty())
    }

    /// Check whether the module has no ifuncs. Refuses an interrupted owner.
    pub fn ifunc_empty(&'ctx self) -> IrResult<bool> {
        self.core().require_coherent()?;
        Ok(self.core().ifunc_empty())
    }

    /// Check whether the module has no globals. Refuses an interrupted owner.
    pub fn global_empty(&'ctx self) -> IrResult<bool> {
        self.core().require_coherent()?;
        Ok(self.core().global_empty())
    }

    // ---- Metadata ----
    //
    /// Look up a metadata node by ID. A foreign or absent ID, or an
    /// interrupted table, yields [`None`].
    pub fn metadata_get(&'ctx self, id: MetadataId<B>) -> Option<MetadataKind<B>> {
        self.core().require_coherent().ok()?;
        self.core().metadata_get(id)
    }

    /// Number of numbered metadata nodes. Unnumbered string operands are excluded.
    ///
    /// # Errors
    ///
    /// Returns [`IrError::MutationInterrupted`] after an incomplete publication.
    pub fn metadata_count(&self) -> IrResult<usize> {
        let core = self.core();
        core.require_coherent()?;
        Ok(core.stored_metadata_count())
    }

    /// Look up a named node, as in `Module::getNamedMetadata`. An absent
    /// name or an interrupted table yields [`None`].
    pub fn named_metadata(&'ctx self, name: &NamedMetadataName) -> Option<NamedMetadataId<B>> {
        self.as_view().named_metadata(name)
    }

    /// Clone a named node in this owner. An interrupted table or a
    /// foreign ID yields [`None`].
    pub fn named_metadata_get(&'ctx self, id: NamedMetadataId<B>) -> Option<NamedMetadataNode<B>> {
        self.core().require_coherent().ok()?;
        self.core().named_metadata_get(id)
    }

    /// Number of named metadata nodes.
    ///
    /// # Errors
    ///
    /// Returns [`IrError::MutationInterrupted`] after an incomplete publication.
    pub fn named_metadata_count(&self) -> IrResult<usize> {
        let core = self.core();
        core.require_coherent()?;
        Ok(core.stored_named_metadata_count())
    }

    // ---- Module flags ----
    //
    // Backed entirely by the `llvm.module.flags` named metadata node — each
    // flag is the three-operand tuple `!{i32 behavior, !"key", value}`
    // upstream stores, so parsed IR, the printer, and the round-trip
    // contract are untouched. The typed vocabulary lives in
    // [`crate::module_flags`].

    /// Crate-internal: the operand ids of a metadata tuple, with
    /// [`MetadataKind::Ref`] links followed. `None` when the node is not a
    /// tuple — the `dyn_cast<MDNode>` shape.
    pub(crate) fn metadata_tuple_operands(
        &'ctx self,
        id: MetadataId<B>,
    ) -> Option<Vec<MetadataId<B>>> {
        let id = id.into_stored(self.core().id()).ok()?;
        Some(
            self.core()
                .metadata_tuple_operands(id)?
                .into_iter()
                .map(MetadataId::from_stored)
                .collect(),
        )
    }

    /// Crate-internal: the string behind a metadata operand, with
    /// [`MetadataKind::Ref`] links followed. `None` for anything that is not
    /// an `MDString` — the `dyn_cast_or_null<MDString>` shape.
    pub(crate) fn metadata_string_value(&'ctx self, id: MetadataId<B>) -> Option<String> {
        let id = id.into_stored(self.core().id()).ok()?;
        self.core().metadata_string_value(id)
    }

    /// Crate-internal: the bit width and value of a constant-integer metadata
    /// operand, with [`MetadataKind::Ref`] links followed. `None` for anything
    /// that is not a `ConstantInt` — the
    /// `mdconst::dyn_extract_or_null<ConstantInt>` shape.
    pub(crate) fn metadata_constant_int_value(
        &'ctx self,
        id: MetadataId<B>,
    ) -> Option<(u32, ApInt)> {
        let id = id.into_stored(self.core().id()).ok()?;
        self.core().metadata_constant_int_value(id)
    }

    /// Crate-internal: the global value behind a constant metadata operand,
    /// with [`MetadataKind::Ref`] links followed. `None` for anything that is
    /// not a `GlobalValue` — the `mdconst::dyn_extract_or_null<GlobalValue>`
    /// shape.
    pub(crate) fn metadata_constant_global_value(
        &'ctx self,
        id: MetadataId<B>,
    ) -> Option<Value<'ctx, B>> {
        let id = id.into_stored(self.core().id()).ok()?;
        let slot = self.core().metadata_constant_global_value(id)?;
        let ty = self.core().ctx.value_data(slot).ty;
        Some(Value::from_parts(slot, self.capability_ref(), ty))
    }

    /// Verify the module and consume it into the `Verified` state.
    ///
    /// A completed pass verification covers this transition until the next
    /// semantic edit or fresh constant user. Explicit unverify discards it.
    /// The owned core is **moved** into the new-state token; the `Unverified`
    /// token is gone, which is the whole point of the linear typestate. (This
    /// is also why `Module` must never grow a `Drop` impl — moving a field out
    /// of a `Drop` type is E0509.)
    pub fn verify(mut self) -> IrResult<Module<B, Verified>> {
        // A managed CFG repair can already have verified this exact state.
        // Consume its evidence before advancing the public generation.
        ModuleView::<B>::new(self.core()).verify_for_pass()?;
        let next_generation = self
            .core
            .verification_generation
            .0
            .checked_add(1)
            .ok_or(IrError::VerificationGenerationExhausted)?;
        self.core.verification_generation = VerificationGeneration(next_generation);
        Ok(Module {
            core: self.core,
            registration: self.registration,
            _brand: PhantomData,
            _state: PhantomData,
        })
    }
}

impl<B: ModuleBrand> Module<B, Verified> {
    /// Total number of instructions linked into the verified module's functions.
    pub fn instruction_count(&self) -> usize {
        self.core().stored_instruction_count()
    }

    /// Number of numbered metadata nodes. Unnumbered string operands are excluded.
    pub fn metadata_count(&self) -> usize {
        self.core().stored_metadata_count()
    }

    /// Number of named metadata nodes.
    pub fn named_metadata_count(&self) -> usize {
        self.core().stored_named_metadata_count()
    }

    /// Value of a flag in the verified module, if present.
    pub fn module_flag(&self, key: &ModuleFlagKey) -> Option<MetadataId<B>> {
        self.core().module_flag(key)
    }

    /// The verified module's flags in metadata order.
    pub fn module_flags(
        &self,
    ) -> impl ExactSizeIterator<Item = ModuleFlagEntry<B>> + DoubleEndedIterator + FusedIterator + use<B>
    {
        self.core().module_flags()
    }

    /// Snapshot the verified module's numbered attribute groups in numerical order.
    pub fn attribute_groups(
        &self,
    ) -> impl ExactSizeIterator<Item = (u32, AttributeStorage)>
    + DoubleEndedIterator
    + core::iter::FusedIterator
    + use<B> {
        self.core().attribute_groups().into_iter()
    }

    /// The numbered attribute group, if present in this verified module.
    pub fn attribute_group(&self, id: u32) -> Option<AttributeStorage> {
        self.core().attribute_group(id)
    }

    /// Iterate functions directly under this verified borrow. A shared
    /// [`ModuleView`] without this witness checks admission when capturing
    /// a new snapshot.
    pub fn functions(
        &self,
    ) -> impl ExactSizeIterator<Item = FunctionView<'_, B>> + DoubleEndedIterator + FusedIterator + '_
    {
        self.core().iter_functions::<B>().map(FunctionView::new)
    }

    /// Iterate globals in declaration order at [`ReadOnly`]. The verified
    /// owner provides admission for the lifetime of this borrow.
    pub fn globals(
        &self,
    ) -> impl ExactSizeIterator<Item = GlobalVariable<'_, B, ReadOnly>>
    + DoubleEndedIterator
    + FusedIterator
    + '_ {
        self.module_ref().globals()
    }

    /// Strip the verified state after mutation is required. Moves the owned
    /// core into the `Unverified` token.
    pub fn unverify(self) -> Module<B, Unverified> {
        self.as_view().discard_verification();
        self.into_pass_token()
    }

    // Only the driver may carry the last verification into a managed edit.
    pub(crate) fn into_pass_token(self) -> Module<B, Unverified> {
        Module {
            core: self.core,
            registration: self.registration,
            _brand: PhantomData,
            _state: PhantomData,
        }
    }
}

impl<B: ModuleBrand> Module<B, Unverified> {
    /// Count all linked instructions in this module's functions, following
    /// `Module::getInstructionCount` in `llvm/lib/IR/Module.cpp`.
    /// Declarations contribute zero. The count takes no instruction snapshot.
    ///
    /// # Errors
    ///
    /// Returns [`IrError::MutationInterrupted`] after an incomplete publication.
    ///
    /// ```
    /// use llvmkit_ir::{Dyn, IrBuilder, IntValue, Linkage, Module};
    ///
    /// # fn main() -> Result<(), llvmkit_ir::IrError> {
    /// let mut module = Module::dynamic("count")?;
    /// let mut key = module.layout_token();
    /// let m = key.module();
    /// assert_eq!(m.instruction_count()?, 0);
    ///
    /// let i32_ty = m.i32_type();
    /// let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    /// let f = key.globals().add_function_dyn("f", fn_ty, Linkage::External)?;
    /// let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    ///
    /// let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
    /// let n: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    /// let sum = b.int_add(n, 1_i32, "sum")?;
    /// b.ret(m.resolve(sum)?)?;
    /// assert_eq!(m.instruction_count()?, 2);
    /// # Ok(()) }
    /// ```
    pub fn instruction_count(&self) -> IrResult<usize> {
        let core = self.core();
        core.require_coherent()?;
        Ok(core.stored_instruction_count())
    }

    /// Value of a flag, if present. Refuses an interrupted owner.
    pub fn module_flag(&self, key: &ModuleFlagKey) -> IrResult<Option<MetadataId<B>>> {
        self.core().require_coherent()?;
        Ok(self.core().module_flag(key))
    }

    /// Snapshot well-formed flags in metadata order. An interrupted owner
    /// refuses the capture, and verification checks malformed tuples.
    pub fn module_flags(
        &self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = ModuleFlagEntry<B>> + DoubleEndedIterator + FusedIterator + use<B>,
    > {
        self.core().require_coherent()?;
        Ok(self.core().module_flags())
    }

    /// Snapshot the numbered groups in numerical order. Earlier snapshots
    /// retain their contents if a subsequent publication is interrupted.
    ///
    /// # Errors
    /// Returns [`IrError::MutationInterrupted`] after a partial write.
    pub fn attribute_groups(
        &self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = (u32, AttributeStorage)>
        + DoubleEndedIterator
        + core::iter::FusedIterator
        + use<B>,
    > {
        let core = self.core();
        core.require_coherent()?;
        Ok(core.attribute_groups().into_iter())
    }

    /// The group printed as `#id`, or `None` if it is absent.
    ///
    /// # Errors
    /// Returns [`IrError::MutationInterrupted`] after a partial write.
    pub fn attribute_group(&self, id: u32) -> IrResult<Option<AttributeStorage>> {
        let core = self.core();
        core.require_coherent()?;
        Ok(core.attribute_group(id))
    }

    /// Recover the proof carried into a managed edit only when it still
    /// describes the original state. The driver's entry observation fences
    /// the first publication. A loan alone leaves verification intact.
    /// Both semantic writes and newly interned users change the key.
    pub(crate) fn recover_verification(
        self,
        before: AnalysisRevision,
    ) -> Result<Module<B, Verified>, Self> {
        let view = self.as_view();
        if !view.matches_analysis_revision(before) || !view.verified_for_pass() {
            return Err(self);
        }
        Ok(Module {
            core: self.core,
            registration: self.registration,
            _brand: PhantomData,
            _state: PhantomData,
        })
    }

    /// The permission to change this module's layout: which instructions are
    /// in which block and in what order. Every builder, and every edit that
    /// can invalidate a position (inserting, erasing, detaching or moving an
    /// instruction; splitting or splicing a block), borrows it `&mut`, so at
    /// most one editor works on the module at a time and the borrow checker
    /// says so. See `docs/design/layout-token-design.md`.
    ///
    /// The token borrows the module `&mut`, so it names exactly this module,
    /// at most one exists at a time, it cannot outlive the module, and
    /// [`verify`](Module::verify) cannot run while it is alive — all four by
    /// the borrow checker, with nothing checked at run time. Read the module
    /// through the token while it lives:
    ///
    /// ```ignore
    /// let mut key = module.layout_token();
    /// let m = key.module();          // `&Module`, usable while builders hold `key`
    /// let b = IrBuilder::new(&mut key);
    /// ```
    pub fn layout_token(&mut self) -> LayoutToken<'_, B> {
        LayoutToken::over(self)
    }

    /// Re-stamp this token `Verified` **without re-running the verifier**.
    ///
    /// Crate-internal plumbing for the read-only `Dyn…` pass pipelines
    /// (`crate::pass_manager`): a boxed pass runs behind an erased trait whose
    /// entry point is typed to take a `&Module<Unverified>` mutation token, but a
    /// read-only container holds only `Inspect` passes — whose rung token is `()`,
    /// so the reference is projected away and never reaches a mutator. The
    /// container therefore [`unverify`](Module::unverify)s once, lends the
    /// resulting token to the erased signature, and re-stamps it here on the way
    /// out (no re-verification; D8). The container's `push` bound
    /// (`Inspect`-only) is what makes the no-mutation invariant structural
    /// rather than assumed.
    ///
    /// This replaces the old `scratch_unverified`, which handed out a *second*
    /// live token over the same storage — impossible now that a token owns its
    /// core, and undesirable regardless.
    pub(crate) fn assume_verified(self) -> Module<B, Verified> {
        Module {
            core: self.core,
            registration: self.registration,
            _brand: PhantomData,
            _state: PhantomData,
        }
    }
}

// `&'ctx TypeData` borrows are *not* mutated; they point into a
// `boxcar::Vec` that only ever appends. The `RefCell`s inside `Context`
// guard hashmap mutation, never the arena, so iteration / accessor
// borrows of payload data are safe even while construction proceeds.
//
// `Module<B, S>: !Sync` falls out of those `RefCell` fields: a module is not
// shared between threads. It *is* `Send` — it owns its storage and borrows
// nothing, and the brand rides as `Invariant<B>`, which is `Send` whatever `B`
// is — so a module can be moved to another thread mid-authoring and finished
// there. See `tests/module_send.rs`.

impl<B: ModuleBrand, S> Module<B, S> {
    /// Print this module with `uselistorder` directives, mirroring
    /// `Module::print` with `ShouldPreserveUseListOrder` set — what `llvm-as`
    /// and `opt -S -preserve-ll-uselistorder` pass, and what plain
    /// [`Display`](core::fmt::Display) (the `llvm-dis` default) does not.
    pub fn preserving_use_list_order(&self) -> PreservedUseListOrder<'_, B, S> {
        PreservedUseListOrder { module: self }
    }
}

impl<B: ModuleBrand, S> core::fmt::Display for Module<B, S> {
    /// Print the module as textual `.ll`. Mirrors `Module::print` from
    /// `llvm/lib/IR/AsmWriter.cpp` **with its defaults**, which include
    /// `ShouldPreserveUseListOrder = false` — so no `uselistorder` directives,
    /// exactly as `llvm-dis` prints. Ask for
    /// [`Module::preserving_use_list_order`] to get them.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        crate::asm_writer::fmt_module(f, &self.core)
    }
}

/// A [`Display`](core::fmt::Display) adapter that prints a module with
/// `uselistorder` / `uselistorder_bb` directives, mirroring `Module::print`
/// with `ShouldPreserveUseListOrder` set.
///
/// Nothing is stored to make this work: the directives are *derived* from the
/// module's actual use lists by `AsmWriter::predictUseListOrder`, so a module
/// assembled by hand prints them as readily as one parsed from `.ll`.
#[must_use = "this is a Display adapter; it prints nothing until formatted"]
pub struct PreservedUseListOrder<'a, B: ModuleBrand, S> {
    module: &'a Module<B, S>,
}

impl<B: ModuleBrand, S> core::fmt::Display for PreservedUseListOrder<'_, B, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        crate::asm_writer::fmt_module_with_options(f, &self.module.core, true)
    }
}
