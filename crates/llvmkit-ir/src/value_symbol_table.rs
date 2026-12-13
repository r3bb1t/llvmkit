//! Name → value lookup. Mirrors the public face of
//! `llvm/include/llvm/IR/ValueSymbolTable.h`.
//!
//! Storage shape is a flat `HashMap<String, ValueSlot>`. The upstream C++ class
//! layers a `StringMap` on top of `Value::ValueName` slots to amortise renames;
//! llvmkit keeps the simpler flat map while mirroring LLVM's `createValueName`,
//! `removeValueName`, `lookup`, and `LastUnique` suffix behavior. The name a
//! value ends up with lives on its `ValueData::name`, which stands for the
//! `ValueName` upstream keeps on the value.
//!
//! Two kinds of table exist, as upstream: one per function for its locals
//! (`Function::getValueSymbolTable`), and one per module for every global
//! value — functions, global variables, aliases and ifuncs alike
//! (`Module::getValueSymbolTable`).

use core::cell::Cell;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
use super::module::ModuleCore;
use super::module::{PendingSemanticEdit, PublicationAuthority};
use super::publication_cell::{PublicationCell, PublicationStorage};
use super::value::ValueSlot;
use crate::{IrError, IrResult, NamedPublicationError};

/// A binding, its spelling on the value and the suffix counter change
/// under one edit. Selecting a name reads the counter without advancing it.
#[derive(Debug)]
pub(crate) struct ValueSymbolTable {
    by_name: PublicationStorage<HashMap<String, ValueSlot>>,
    last_unique: PublicationCell<u32>,
    // Let a unit test fill the suffix space without allocating billions of names.
    #[cfg(test)]
    test_suffix_mask: PublicationCell<Option<u32>>,
}

fn unique_spelling(requested: &str, suffix: u32, append_dot: bool) -> String {
    // Like LLVM's SmallString, format the suffix without a temporary heap
    // string. Size the final spelling once for the exact suffix and prefix.
    let mut digits = itoa::Buffer::new();
    let decimal = digits.format(suffix);
    let mut candidate =
        String::with_capacity(requested.len() + decimal.len() + usize::from(append_dot));
    candidate.push_str(requested);
    if append_dot {
        candidate.push('.');
    }
    candidate.push_str(decimal);
    candidate
}

/// A spelling chosen against the live table plus any earlier members
/// of this compound edit. There is no callback between planning and
/// publication. Consume these in declaration order under the same guard.
pub(super) struct PreparedLocalName<'a> {
    table: &'a ValueSymbolTable,
    spelling: String,
    suffix: u32,
}

impl PreparedLocalName<'_> {
    /// Set the new binding before dropping the old one, as in
    /// `Value::setNameImpl`. A moved value may still carry the spelling
    /// it had in another table, hence the identity check on removal.
    pub(super) fn publish(self, edit: &PendingSemanticEdit<'_>, id: ValueSlot) {
        let value = edit.core().context().value_data(id);
        let mut current = value.name.write(edit);
        let next = if self.spelling.is_empty() {
            None
        } else {
            self.table
                .bind(edit, self.spelling.clone(), id, self.suffix);
            Some(self.spelling)
        };
        if let Some(old) = current.as_deref()
            && Some(old) != next.as_deref()
        {
            self.table.remove_value_name(edit, old, id);
        }
        *current = next;
    }
}

/// A temporary overlay for names reserved by an edit. Existing bindings
/// remain in the live table. Nothing changes there if preflight fails.
pub(super) struct LocalNamePlan<'a> {
    table: &'a ValueSymbolTable,
    pending: HashSet<String>,
    suffix: u32,
}

impl<'a> LocalNamePlan<'a> {
    pub(super) fn prepare(
        &mut self,
        requested: &str,
    ) -> Result<PreparedLocalName<'a>, NamedPublicationError> {
        let spelling = self
            .table
            .select(requested, false, &mut self.suffix, |name| {
                self.pending.contains(name)
            })?;
        if !spelling.is_empty() {
            self.pending.insert(spelling.clone());
        }
        Ok(PreparedLocalName {
            table: self.table,
            spelling,
            suffix: self.suffix,
        })
    }
}

/// FunctionBuilder may set a slot repeatedly. Simulate the renames
/// against an empty namespace, releasing the previous spelling only
/// after choosing its replacement, like Value::setNameImpl.
pub(super) struct ParameterNames {
    names: HashMap<usize, String>,
    suffix: u32,
}

impl ParameterNames {
    pub(super) fn prepare(count: usize, requests: Vec<(u32, String)>) -> IrResult<Self> {
        let mut names = HashMap::<usize, String>::new();
        let empty = ValueSymbolTable::new();
        let mut plan = empty.local_name_plan();
        for (index, requested) in requests {
            let slot = usize::try_from(index).unwrap_or(usize::MAX);
            if slot >= count {
                return Err(IrError::ArgumentIndexOutOfRange { index: slot, count });
            }
            if names.get(&slot).is_some_and(|name| name == &requested) {
                continue;
            }
            let name = plan.prepare(&requested)?;
            if let Some(old) = names.insert(slot, name.spelling) {
                plan.pending.remove(&old);
            }
        }
        Ok(Self {
            names,
            suffix: plan.suffix,
        })
    }

    pub(super) fn publish(
        self,
        edit: &PendingSemanticEdit<'_>,
        table: &ValueSymbolTable,
        args: &[ValueSlot],
    ) {
        table.last_unique.set(edit, self.suffix);
        for (index, name) in self.names {
            // The declaration used the exact signature admitted in prepare.
            table.bind_fresh(edit, args[index], &name);
        }
    }
}

impl ValueSymbolTable {
    pub(crate) fn new() -> Self {
        Self {
            by_name: PublicationStorage::new(HashMap::new()),
            last_unique: PublicationCell::new(0),
            #[cfg(test)]
            test_suffix_mask: PublicationCell::new(None),
        }
    }

    pub(super) fn validate_name(requested: &str) -> Result<(), NamedPublicationError> {
        if requested.contains('\0') {
            return Err(NamedPublicationError::ContainsNul(requested.to_owned()));
        }
        Ok(())
    }

    /// LLVM advances the same uint32_t counter for each collision,
    /// including across distinct requested names. Use a private copy
    /// until the associated publication succeeds. The starting suffix
    /// is the last candidate before a full cycle.
    fn select(
        &self,
        requested: &str,
        append_dot: bool,
        suffix: &mut u32,
        pending: impl Fn(&str) -> bool,
    ) -> Result<String, NamedPublicationError> {
        Self::validate_name(requested)?;
        let names = self.by_name.borrow();
        let occupied = |name: &str| names.contains_key(name) || pending(name);
        if requested.is_empty() || !occupied(requested) {
            return Ok(requested.to_owned());
        }
        let mask = u32::MAX;
        #[cfg(test)]
        let mask = self.test_suffix_mask.get().unwrap_or(mask);
        for _ in 0..=mask {
            *suffix = suffix.wrapping_add(1) & mask;
            let candidate = unique_spelling(requested, *suffix, append_dot);
            if !occupied(&candidate) {
                return Ok(candidate);
            }
        }
        Err(NamedPublicationError::NameExhausted)
    }

    pub(super) fn local_name_plan(&self) -> LocalNamePlan<'_> {
        LocalNamePlan {
            table: self,
            pending: HashSet::new(),
            suffix: self.last_unique.get(),
        }
    }

    pub(super) fn prepare_local_names<'a>(
        &self,
        requested: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<PreparedLocalName<'_>>, NamedPublicationError> {
        let mut plan = self.local_name_plan();
        requested
            .into_iter()
            .map(|name| plan.prepare(name))
            .collect()
    }

    pub(super) fn prepare_local_name(
        &self,
        requested: &str,
    ) -> Result<PreparedLocalName<'_>, NamedPublicationError> {
        self.prepare_name(requested, false)
    }

    pub(super) fn prepare_name(
        &self,
        requested: &str,
        append_dot: bool,
    ) -> Result<PreparedLocalName<'_>, NamedPublicationError> {
        let mut suffix = self.last_unique.get();
        let spelling = self.select(requested, append_dot, &mut suffix, |_| false)?;
        Ok(PreparedLocalName {
            table: self,
            spelling,
            suffix,
        })
    }

    /// The caller has already selected a fresh global or argument binding.
    pub(super) fn bind_fresh(&self, edit: &PendingSemanticEdit<'_>, id: ValueSlot, name: &str) {
        if !name.is_empty() {
            self.bind(edit, name.to_owned(), id, self.last_unique.get());
            *edit.core().context().value_data(id).name.write(edit) = Some(name.to_owned());
        }
    }

    fn bind(&self, edit: &PendingSemanticEdit<'_>, name: String, id: ValueSlot, suffix: u32) {
        self.by_name.write(edit).insert(name, id);
        self.last_unique.set(edit, suffix);
    }

    /// Reserve the publication before handing the spelling to the
    /// instruction allocator. No nested publication can claim this name
    /// between selection and binding. Callers finish user conversions first.
    pub(super) fn insert_local_name<T, E: From<NamedPublicationError>>(
        &self,
        owner: PublicationAuthority<'_, '_>,
        writer: Option<&Cell<u64>>,
        requested: &str,
        insert: impl FnOnce(&PendingSemanticEdit<'_>, String) -> Result<(ValueSlot, T), E>,
    ) -> Result<T, E> {
        let name = self.prepare_local_name(requested)?;
        let edit = owner
            .begin_publication(writer)
            .map_err(NamedPublicationError::from)?;
        let (slot, value) = insert(&edit, name.spelling.clone())?;
        self.bind(&edit, name.spelling, slot, name.suffix);
        edit.complete();
        Ok(value)
    }

    #[cfg(test)]
    fn create_value_name(
        &self,
        owner: &ModuleCore,
        requested: &str,
        id: ValueSlot,
        append_dot: bool,
    ) -> String {
        let name = self
            .prepare_name(requested, append_dot)
            .expect("available spelling");
        let edit = owner.begin_semantic_edit().expect("fresh revision");
        self.bind(&edit, name.spelling.clone(), id, name.suffix);
        edit.complete();
        name.spelling
    }

    /// The value named `name`, if any. Mirrors `ValueSymbolTable::lookup`;
    /// llvmkit's tables carry no `MaxNameSize`, so there is no truncation to
    /// mirror.
    pub(crate) fn lookup(&self, name: &str) -> Option<ValueSlot> {
        self.by_name.borrow().get(name).copied()
    }

    pub(super) fn remove_binding(&self, edit: &PendingSemanticEdit<'_>, id: ValueSlot) {
        let value = edit.core().context().value_data(id);
        if let Some(name) = value.name.borrow().as_deref() {
            self.remove_value_name(edit, name, id);
        }
    }

    fn remove_value_name(&self, edit: &PendingSemanticEdit<'_>, name: &str, id: ValueSlot) {
        let mut map = self.by_name.write(edit);
        if map.get(name).copied() == Some(id) {
            map.remove(name);
        }
    }
}

#[cfg(test)]
#[path = "value_symbol_table_tests/exhaustion.rs"]
mod exhaustion;

#[cfg(test)]
mod tests {
    use super::ValueSymbolTable;
    use crate::value::ValueSlot;
    use crate::{InvalidValueNameReason, IrError};

    /// The uniquing counter wraps past `u32::MAX` instead of stopping.
    /// `ValueSymbolTable::makeUniqueName` writes `++LastUnique`, and
    /// `LastUnique` is a `uint32_t` (`llvm/include/llvm/IR/ValueSymbolTable.h`),
    /// so the increment after `UINT32_MAX` is 0 and the search goes on. No
    /// upstream unit test drives the counter that far; the expected names are
    /// derived from that routine. Positive control: below the limit the
    /// counter steps by one.
    #[test]
    fn the_unique_name_counter_wraps_like_upstreams_uint32_t() {
        let mut owner = crate::Module::dynamic("instruction-name").expect("create test module");
        let layout = owner.layout_token();
        let core = layout.module().core_ref();
        let table = ValueSymbolTable::new();
        assert_eq!(
            table.create_value_name(core, "a", ValueSlot::from_index(0), true),
            "a"
        );

        let edit = core.begin_semantic_edit().expect("test suffix");
        table.last_unique.set(&edit, 41);
        edit.complete();
        assert_eq!(
            table.create_value_name(core, "a", ValueSlot::from_index(1), true),
            "a.42"
        );

        let edit = core.begin_semantic_edit().expect("test suffix");
        table.last_unique.set(&edit, u32::MAX - 1);
        edit.complete();
        assert_eq!(
            table.create_value_name(core, "a", ValueSlot::from_index(2), true),
            "a.4294967295"
        );
        assert_eq!(
            table.create_value_name(core, "a", ValueSlot::from_index(3), true),
            "a.0"
        );
        assert_eq!(table.last_unique.get(), 0);
    }

    /// llvmkit-specific reservation test. The naming order follows
    /// `llvm/lib/IR/ValueSymbolTable.cpp::ValueSymbolTable::makeUniqueName`.
    #[test]
    fn checked_name_publication_preserves_the_next_suffix_on_refusal() {
        let mut owner = crate::Module::dynamic("instruction-name").expect("create test module");
        let layout = owner.layout_token();
        let core = layout.module().core_ref();
        let table = ValueSymbolTable::new();
        let original = ValueSlot::from_index(0);
        let collision = ValueSlot::from_index(1);
        let emitted = ValueSlot::from_index(2);
        assert_eq!(table.create_value_name(core, "sum", original, false), "sum");
        assert_eq!(
            table.create_value_name(core, "sum0", collision, false),
            "sum0"
        );
        let edit = core.begin_semantic_edit().expect("test suffix");
        table.last_unique.set(&edit, u32::MAX);
        edit.complete();

        assert!(matches!(
            table.insert_local_name::<(), IrError>(
                layout.publication_authority(),
                None,
                "sum\0",
                |_, _| { panic!("invalid names must be refused before insertion") }
            ),
            Err(IrError::InvalidValueName {
                reason: InvalidValueNameReason::ContainsNul,
                ..
            })
        ));
        core.with_assembly_observation(|| {
            assert!(matches!(
                table.insert_local_name::<(), IrError>(
                    layout.publication_authority(),
                    None,
                    "sum",
                    |_, _| { panic!("refused publication must precede allocation") }
                ),
                Err(IrError::MutationWhilePrinting)
            ));
            Ok(())
        })
        .expect("observe the table during refusal");
        assert_eq!(table.last_unique.get(), u32::MAX);
        assert_eq!(table.lookup("sum1"), None);

        let spelling = table
            .insert_local_name(
                layout.publication_authority(),
                None,
                "sum",
                |_, spelling| Ok::<_, IrError>((emitted, spelling)),
            )
            .expect("emit into the selected vacancy");
        assert_eq!(spelling, "sum1");
        assert_eq!(table.last_unique.get(), 1);
        assert_eq!(table.lookup("sum"), Some(original));
        assert_eq!(table.lookup("sum0"), Some(collision));
        assert_eq!(table.lookup(&spelling), Some(emitted));
    }
}
