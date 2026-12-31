//! Disposable ownership model. One function per graph, with type i64 -> i64.
#![forbid(unsafe_code)]
use std::marker::PhantomData;

type Exact<T> = PhantomData<fn(T) -> T>;

mod build;
mod ir;
mod owner;
mod package;

pub use build::*;
pub use generativity::make_guard;
pub use ir::{AddInst, Draft, Edit, Id, Module, Plan, Target, Value, Writer};
pub use ir::{Address, AddressId, Field, Input, StructAddress, Word};
pub use owner::{Family, Owned, Start};
pub use package::{Child, Site, Tag};
