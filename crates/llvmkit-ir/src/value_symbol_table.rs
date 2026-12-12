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

use core::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use crate::value::{ValueData, ValueSlot};
use crate::{BuilderError, InvalidValueNameReason, IrError, IrResult};

/// Flat name → value-id table. Wrapped in `RefCell` so the same
/// `&'ctx Function<'ctx>` borrow can read and write it.
#[derive(Debug, Default)]
pub(crate) struct ValueSymbolTable {
    by_name: RefCell<HashMap<String, ValueSlot>>,
    last_unique: Cell<u32>,
    // Let a unit test fill the suffix space without allocating billions of names.
    #[cfg(test)]
    test_suffix_mask: Option<u32>,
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

impl ValueSymbolTable {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Validate and reserve a fresh instruction's nonempty name before inserting it.
    ///
    /// The private insertion closure puts the selected name directly in the
    /// new value. It must leave the table alone and retain the edit guard
    /// until this method returns. A failed insertion leaves the bindings
    /// and suffix counter unchanged.
    pub(super) fn insert_local_name<T>(
        &self,
        requested: &str,
        insert: impl FnOnce(String) -> IrResult<(ValueSlot, T)>,
    ) -> IrResult<T> {
        if requested.contains('\0') {
            return Err(IrError::InvalidValueName {
                name: requested.to_owned(),
                reason: InvalidValueNameReason::ContainsNul,
            });
        }
        let mut names = self.by_name.borrow_mut();
        // Avoid allocating an owned key for the unchanged spelling on collisions.
        if !names.contains_key(requested)
            && let Entry::Vacant(entry) = names.entry(requested.to_owned())
        {
            let (slot, value) = insert(entry.key().clone())?;
            entry.insert(slot);
            return Ok(value);
        }
        let starting_suffix = self.last_unique.get();
        let mut suffix = starting_suffix;
        loop {
            suffix = suffix.wrapping_add(1);
            #[cfg(test)]
            if let Some(mask) = self.test_suffix_mask {
                suffix &= mask;
            }
            if let Entry::Vacant(entry) = names.entry(unique_spelling(requested, suffix, false)) {
                let (slot, value) = insert(entry.key().clone())?;
                entry.insert(slot);
                self.last_unique.set(suffix);
                return Ok(value);
            }
            if suffix == starting_suffix {
                return Err(BuilderError::InstructionNameExhausted.into());
            }
        }
    }

    pub(crate) fn create_value_name(
        &self,
        requested: &str,
        id: ValueSlot,
        append_dot: bool,
    ) -> String {
        let mut map = self.by_name.borrow_mut();
        if !map.contains_key(requested) {
            let final_name = requested.to_owned();
            map.insert(final_name.clone(), id);
            return final_name;
        }

        loop {
            // `S << ++LastUnique;` on a `uint32_t`, which wraps to 0 past
            // `UINT32_MAX` and keeps searching.
            let next_unique = self.last_unique.get().wrapping_add(1);
            self.last_unique.set(next_unique);

            let candidate = unique_spelling(requested, next_unique, append_dot);
            if !map.contains_key(&candidate) {
                map.insert(candidate.clone(), id);
                return candidate;
            }
        }
    }

    /// The value named `name`, if any. Mirrors `ValueSymbolTable::lookup`;
    /// llvmkit's tables carry no `MaxNameSize`, so there is no truncation to
    /// mirror.
    pub(crate) fn lookup(&self, name: &str) -> Option<ValueSlot> {
        self.by_name.borrow().get(name).copied()
    }

    /// Rename `value` (slot `id`) through this table and store the name it
    /// ends up with: `Value::setNameImpl`'s symbol-table arm, with the
    /// `ValueName` it keeps on the value spelled as [`ValueData::name`]. The
    /// one routine both kinds of table run — a function's for its locals, the
    /// module's for its global values; `append_dot` is
    /// `ValueSymbolTable::makeUniqueName`'s choice, which the caller knows.
    pub(crate) fn set_value_name(
        &self,
        value: &ValueData,
        id: ValueSlot,
        requested: Option<&str>,
        append_dot: bool,
    ) {
        let current = value.name.borrow().clone();
        let final_name = self.rename_value(current.as_deref(), requested, id, append_dot);
        *value.name.borrow_mut() = final_name;
    }

    pub(crate) fn remove_value_name(&self, name: &str, id: ValueSlot) {
        let mut map = self.by_name.borrow_mut();
        if map.get(name).copied() == Some(id) {
            map.remove(name);
        }
    }

    pub(crate) fn rename_value(
        &self,
        current: Option<&str>,
        requested: Option<&str>,
        id: ValueSlot,
        append_dot: bool,
    ) -> Option<String> {
        let current = current.filter(|name| !name.is_empty());
        let requested = requested.filter(|name| !name.is_empty());
        if requested == current {
            return current.map(str::to_owned);
        }

        match requested {
            Some(requested_name) => {
                let final_name = self.create_value_name(requested_name, id, append_dot);
                if let Some(current_name) = current {
                    self.remove_value_name(current_name, id);
                }
                Some(final_name)
            }
            None => {
                if let Some(current_name) = current {
                    self.remove_value_name(current_name, id);
                }
                None
            }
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
        let table = ValueSymbolTable::new();
        assert_eq!(
            table.create_value_name("a", ValueSlot::from_index(0), true),
            "a"
        );

        table.last_unique.set(41);
        assert_eq!(
            table.create_value_name("a", ValueSlot::from_index(1), true),
            "a.42"
        );

        table.last_unique.set(u32::MAX - 1);
        assert_eq!(
            table.create_value_name("a", ValueSlot::from_index(2), true),
            "a.4294967295"
        );
        assert_eq!(
            table.create_value_name("a", ValueSlot::from_index(3), true),
            "a.0"
        );
        assert_eq!(table.last_unique.get(), 0);
    }

    /// llvmkit-specific reservation test. The naming order follows
    /// `llvm/lib/IR/ValueSymbolTable.cpp::ValueSymbolTable::makeUniqueName`.
    #[test]
    fn checked_name_publication_preserves_the_next_suffix_on_refusal() {
        let table = ValueSymbolTable::new();
        let original = ValueSlot::from_index(0);
        let collision = ValueSlot::from_index(1);
        let emitted = ValueSlot::from_index(2);
        assert_eq!(table.create_value_name("sum", original, false), "sum");
        assert_eq!(table.create_value_name("sum0", collision, false), "sum0");
        table.last_unique.set(u32::MAX);

        assert!(matches!(
            table.insert_local_name("sum\0", |_| -> crate::IrResult<(ValueSlot, ())> {
                panic!("invalid names must be refused before insertion")
            }),
            Err(IrError::InvalidValueName {
                reason: InvalidValueNameReason::ContainsNul,
                ..
            })
        ));
        assert!(matches!(
            table.insert_local_name("sum", |spelling| {
                assert_eq!(spelling, "sum1");
                Err::<(ValueSlot, ()), _>(IrError::EditRevisionExhausted)
            }),
            Err(IrError::EditRevisionExhausted)
        ));
        assert_eq!(table.last_unique.get(), u32::MAX);
        assert_eq!(table.lookup("sum1"), None);

        let spelling = table
            .insert_local_name("sum", |spelling| Ok((emitted, spelling)))
            .expect("emit into the selected vacancy");
        assert_eq!(spelling, "sum1");
        assert_eq!(table.last_unique.get(), 1);
        assert_eq!(table.lookup("sum"), Some(original));
        assert_eq!(table.lookup("sum0"), Some(collision));
        assert_eq!(table.lookup(&spelling), Some(emitted));
    }
}
