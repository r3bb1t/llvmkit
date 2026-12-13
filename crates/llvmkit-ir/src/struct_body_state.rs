//! Body-state typestate for [`crate::StructType`] (Doctrine D1 --
//! make invalid states unrepresentable).
//!
//! LLVM's `StructType::setBody` (`lib/IR/Type.cpp`) requires an
//! identified struct without a body. `Opaque` identifies a declaration
//! observed before its body was set. A retained declaration may later
//! observe a definition. The writer checks for a body before publishing.
//! The returned `BodySet` view establishes that the fields are fixed and
//! cannot be passed to the typed writer a second time.
//!
//! [`StructBodyDyn`] is the runtime-checked default used by parsed
//! modules and existing single-shot constructors that leave the
//! body-set determination to runtime.

use crate::value::sealed;

/// Sealed marker trait for the [`crate::StructType`] body-state
/// type parameter. The three implementors are [`Opaque`],
/// [`BodySet`], and [`StructBodyDyn`]; external crates cannot invent
/// new states.
pub trait StructBodyState: sealed::Sealed + 'static {}

/// Marker: this named struct was obtained while its body was absent.
/// Check the live body before publishing a definition.
#[derive(Debug, Clone, Copy)]
pub struct Opaque;

/// Marker: the struct has a fixed field list. Mirrors LLVM's
/// `StructType::isOpaque() == false`.
#[derive(Debug, Clone, Copy)]
pub struct BodySet;

/// Runtime-checked marker for parsed / legacy code paths. Serves as
/// the default so existing `StructType<'ctx>` references continue to
/// compile.
#[derive(Debug, Clone, Copy)]
pub struct StructBodyDyn;

impl sealed::Sealed for Opaque {}
impl sealed::Sealed for BodySet {}
impl sealed::Sealed for StructBodyDyn {}

impl StructBodyState for Opaque {}
impl StructBodyState for BodySet {}
impl StructBodyState for StructBodyDyn {}
