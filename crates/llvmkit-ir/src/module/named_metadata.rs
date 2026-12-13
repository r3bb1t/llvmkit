//! Publication of named metadata and the flags stored in !llvm.module.flags.
//! LLVM Module.cpp and Metadata.cpp use a list of NamedMDNodes. Here their
//! positions are stable IDs, and a write needs its owner's pending edit.

use super::{
    LayoutToken, MetadataId, MetadataKind, ModuleBrand, ModuleFlagBehavior, ModuleFlagKey,
    ModuleRef, NamedMetadataId, NamedMetadataName, NamedMetadataNode, NamedMetadataSlot,
    PendingSemanticEdit, ReadOnly, StoredBrand, ValueId, ValueSlotAccess,
};
use crate::{IrResult, ModuleEditor};

impl<B: ModuleBrand> LayoutToken<'_, B> {
    /// Get or create a node, as in `Module::getOrInsertNamedMetadata`.
    /// An existing node needs no revision.
    pub fn get_or_insert_named_metadata(
        &mut self,
        name: impl Into<NamedMetadataName>,
    ) -> IrResult<NamedMetadataId<B>> {
        let name = name.into();
        let core = self.module().core_ref();
        core.require_coherent()?;
        if let Some(id) = core.named_metadata(&name) {
            return Ok(NamedMetadataId::from_stored(id));
        }
        let edit = self.publication_authority().begin_semantic_edit()?;
        let id = edit.insert_named_metadata(name);
        edit.complete();
        Ok(NamedMetadataId::from_stored(id))
    }

    /// Append an operand as in `NamedMDNode::addOperand`. Both IDs must
    /// belong to this module.
    pub fn named_metadata_add_operand(
        &mut self,
        id: NamedMetadataId<B>,
        operand: MetadataId<B>,
    ) -> IrResult<()> {
        let core = self.module().core_ref();
        let slot = id.slot_in(core.id())?;
        let operand = MetadataId::from_raw(core.id(), core.metadata_slot_of(operand)?);
        let edit = self.publication_authority().begin_semantic_edit()?;
        core.named_metadata.write(&edit)[slot.0].add_operand(operand);
        edit.complete();
        Ok(())
    }

    /// Drop the operands and preserve the node, as in `NamedMDNode::clearOperands`.
    pub fn named_metadata_clear_operands(&mut self, id: NamedMetadataId<B>) -> IrResult<()> {
        let core = self.module().core_ref();
        let slot = id.slot_in(core.id())?;
        core.require_coherent()?;
        if core.named_metadata.borrow()[slot.0].operands().is_empty() {
            return Ok(());
        }
        let edit = self.publication_authority().begin_semantic_edit()?;
        core.named_metadata.write(&edit)[slot.0].clear_operands();
        edit.complete();
        Ok(())
    }

    /// UpgradeNVVMAnnotations rebuilds retained tuples and replaces the list.
    /// Admit their contents before the first tuple is allocated.
    pub(crate) fn replace_named_metadata_tuples(
        &mut self,
        id: NamedMetadataId<B>,
        tuples: Vec<Vec<MetadataId<B>>>,
    ) -> IrResult<()> {
        if tuples.is_empty() {
            return self.named_metadata_clear_operands(id);
        }
        let core = self.module().core_ref();
        let slot = id.slot_in(core.id())?;
        let tuples = tuples
            .into_iter()
            .map(|operands| {
                operands
                    .into_iter()
                    .map(|id| id.into_stored(core.id()))
                    .collect::<IrResult<Vec<_>>>()
            })
            .collect::<IrResult<Vec<_>>>()?;
        let edit = self.publication_authority().begin_semantic_edit()?;
        {
            let mut named = core.named_metadata.write(&edit);
            let node = &mut named[slot.0];
            node.clear_operands();
            for operands in tuples {
                node.add_operand(edit.named_tuple(operands));
            }
        }
        edit.complete();
        Ok(())
    }

    /// Append one `llvm.module.flags` entry. A foreign value is refused
    /// before the behavior constant, key string or tuple is registered.
    pub fn add_module_flag(
        &mut self,
        behavior: ModuleFlagBehavior,
        key: impl Into<ModuleFlagKey>,
        value: MetadataId<B>,
    ) -> IrResult<()> {
        self.write_flag(behavior, key.into(), value, None)
    }

    /// Replace the first matching key in place or append a new flag, as in
    /// `Module::setModuleFlag`.
    pub fn set_module_flag(
        &mut self,
        behavior: ModuleFlagBehavior,
        key: impl Into<ModuleFlagKey>,
        value: MetadataId<B>,
    ) -> IrResult<()> {
        let key = key.into();
        let core = self.module().core_ref();
        core.require_coherent()?;
        let index = core.module_flag_index(key.key());
        self.write_flag(behavior, key, value, index)
    }

    fn write_flag(
        &mut self,
        behavior: ModuleFlagBehavior,
        key: ModuleFlagKey,
        value: MetadataId<B>,
        index: Option<usize>,
    ) -> IrResult<()> {
        let core = self.module().core_ref();
        let value = MetadataId::from_raw(core.id(), core.metadata_slot_of(value)?);
        let operands = [
            FlagOperand::Integer(behavior.raw()),
            FlagOperand::Text(key.key().to_owned()),
            FlagOperand::Existing(value),
        ];
        let edit = self.publication_authority().begin_semantic_edit()?;
        let flags = core
            .named_metadata(&NamedMetadataName::ModuleFlags)
            .unwrap_or_else(|| edit.insert_named_metadata(NamedMetadataName::ModuleFlags));
        edit.publish_flag(flags, index, operands);
        edit.complete();
        Ok(())
    }

    /// UpgradeModuleFlags reads positions and operands from this module's
    /// snapshot and applies them in order under one guard. Appends leave the
    /// original positions intact, including duplicate keys.
    pub(crate) fn upgrade_flags(&mut self) -> IrResult<bool> {
        let core = self.module().core_ref();
        core.require_coherent()?;
        let Some(flags) = core.named_metadata(&NamedMetadataName::ModuleFlags) else {
            return Ok(false);
        };
        let changes = crate::auto_upgrade::module_flag_changes(core);
        if changes.is_empty() {
            return Ok(false);
        }
        let edit = self.publication_authority().begin_semantic_edit()?;
        for change in changes {
            match change {
                FlagChange::Append(operands) => edit.publish_flag(flags, None, operands),
                FlagChange::Replace(index, operands) => {
                    edit.publish_flag(flags, Some(index), operands)
                }
            }
        }
        edit.complete();
        Ok(true)
    }
}

/// Keep additions and replacements as data until the edit can reserve the
/// revision that will cover their metadata nodes and reverse uses.
pub(crate) enum FlagChange {
    Append([FlagOperand; 3]),
    Replace(usize, [FlagOperand; 3]),
}

pub(crate) enum FlagOperand {
    Existing(MetadataId<StoredBrand>),
    Integer(u32),
    Byte(u8),
    Text(String),
}

impl PendingSemanticEdit<'_> {
    fn insert_named_metadata(&self, name: NamedMetadataName) -> NamedMetadataId<StoredBrand> {
        let core = self.core();
        let mut named = core.named_metadata.write(self);
        let slot = NamedMetadataSlot(named.len());
        named.push(NamedMetadataNode::new(name));
        NamedMetadataId::from_raw(core.id(), slot)
    }

    fn named_tuple(&self, operands: Vec<MetadataId<StoredBrand>>) -> MetadataId<StoredBrand> {
        self.push_metadata(MetadataKind::Tuple {
            distinct: false,
            operands,
        })
    }

    fn publish_flag(
        &self,
        flags: NamedMetadataId<StoredBrand>,
        index: Option<usize>,
        operands: [FlagOperand; 3],
    ) {
        let core = self.core();
        let module = ModuleRef::<StoredBrand, ReadOnly>::new(core);
        let tuple = self.named_tuple(
            operands
                .into_iter()
                .map(|operand| {
                    let slot = match operand {
                        FlagOperand::Existing(id) => return id,
                        FlagOperand::Text(text) => return self.intern_metadata_string(text),
                        FlagOperand::Integer(n) => {
                            module.i32_type().const_int(n).slot_trusting_same_module()
                        }
                        FlagOperand::Byte(n) => {
                            module.i8_type().const_int(n).slot_trusting_same_module()
                        }
                    };
                    self.push_metadata(MetadataKind::Constant(ValueId::from_raw(core.id(), slot)))
                })
                .collect(),
        );
        let mut named = core.named_metadata.write(self);
        let node = &mut named[flags.slot_trusting_same_module().0];
        if let Some(index) = index {
            node.set_operand(index, tuple);
        } else {
            node.add_operand(tuple);
        }
    }
}

impl<B: ModuleBrand> ModuleEditor<'_, B> {
    /// Get or create named metadata during a module rewrite.
    pub fn get_or_insert_named_metadata(
        &mut self,
        name: impl Into<NamedMetadataName>,
    ) -> IrResult<NamedMetadataId<B>> {
        self.borrow_layout().get_or_insert_named_metadata(name)
    }

    /// Append a named metadata operand during a module rewrite.
    pub fn named_metadata_add_operand(
        &mut self,
        id: NamedMetadataId<B>,
        operand: MetadataId<B>,
    ) -> IrResult<()> {
        self.borrow_layout().named_metadata_add_operand(id, operand)
    }

    /// Append a flag during a module rewrite.
    pub fn add_module_flag(
        &mut self,
        behavior: ModuleFlagBehavior,
        key: impl Into<ModuleFlagKey>,
        value: MetadataId<B>,
    ) -> IrResult<()> {
        self.borrow_layout().add_module_flag(behavior, key, value)
    }
}
