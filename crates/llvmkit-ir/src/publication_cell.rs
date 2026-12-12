//! Interior mutation for published module data.
//!
//! Constructors may initialize fresh storage through a unique reference.
//! After publication the writer must hold the owning module's pending edit.
//! Obtain the payload from that edit's core or admit its owner first.

use core::cell::{Cell, Ref, RefCell, RefMut};

use crate::module::PendingSemanticEdit;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PublicationCell<T: Copy>(Cell<T>);

impl<T: Copy> PublicationCell<T> {
    #[inline]
    pub(crate) const fn new(value: T) -> Self {
        Self(Cell::new(value))
    }

    #[inline]
    pub(crate) fn get(&self) -> T {
        self.0.get()
    }

    #[inline]
    pub(crate) fn set(&self, _edit: &PendingSemanticEdit<'_>, value: T) {
        self.0.set(value);
    }

    #[inline]
    pub(crate) fn replace(&self, _edit: &PendingSemanticEdit<'_>, value: T) -> T {
        self.0.replace(value)
    }

    #[inline]
    pub(crate) fn get_mut(&mut self) -> &mut T {
        self.0.get_mut()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PublicationStorage<T>(RefCell<T>);

impl<T> PublicationStorage<T> {
    #[inline]
    pub(crate) const fn new(value: T) -> Self {
        Self(RefCell::new(value))
    }

    #[inline]
    pub(crate) fn borrow(&self) -> Ref<'_, T> {
        self.0.borrow()
    }

    /// Formatting a module during a write must tolerate an active borrow.
    #[inline]
    pub(crate) fn try_borrow(&self) -> Result<Ref<'_, T>, core::cell::BorrowError> {
        self.0.try_borrow()
    }

    /// Keep the mutable borrow shorter than the pending edit, even when
    /// the storage itself has the module's full lifetime.
    #[inline]
    pub(crate) fn write<'edit>(
        &'edit self,
        _edit: &'edit PendingSemanticEdit<'_>,
    ) -> RefMut<'edit, T> {
        self.0.borrow_mut()
    }

    #[inline]
    pub(crate) fn get_mut(&mut self) -> &mut T {
        self.0.get_mut()
    }
}
