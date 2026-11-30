//! Memory access extents from LLVM's `Analysis/MemoryLocation.h`.

use crate::TypeSize;

/// An access extent in bytes. The unbounded cases stay within the underlying object.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LocationExtent {
    /// Exact byte count, possibly scaled by the target's runtime vector scale.
    Exact(TypeSize),
    /// Upper bound on a fixed byte count.
    UpperBound(u64),
    /// Unknown extent starting at the pointer.
    AfterPointer,
    /// Unknown extent that may include bytes before or after the pointer.
    BeforeOrAfterPointer,
}

/// Canonical extent of a memory access.
///
/// Mirrors LLVM's `LocationSize` without its hash-table sentinels.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LocationSize(LocationExtent);

impl LocationSize {
    /// Largest magnitude that LLVM 22.1.4 represents without widening.
    const MAX_VALUE: u64 = (1_u64 << 62) - 5;

    /// Exact byte count, or an unknown forward extent when it exceeds LLVM's limit.
    pub const fn precise(bytes: TypeSize) -> Self {
        if bytes.known_min_value() > Self::MAX_VALUE {
            Self::after_pointer()
        } else {
            Self(LocationExtent::Exact(bytes))
        }
    }

    /// Fixed upper bound. Zero is exact, and scalable or oversized bounds widen.
    pub const fn upper_bound(bytes: TypeSize) -> Self {
        match bytes.fixed_value() {
            Some(0) => Self::precise(bytes),
            Some(bytes) if bytes <= Self::MAX_VALUE => Self(LocationExtent::UpperBound(bytes)),
            _ => Self::after_pointer(),
        }
    }

    /// Unknown extent from the pointer to the end of its underlying object.
    pub const fn after_pointer() -> Self {
        Self(LocationExtent::AfterPointer)
    }

    /// Unknown extent anywhere within the pointer's underlying object.
    pub const fn before_or_after_pointer() -> Self {
        Self(LocationExtent::BeforeOrAfterPointer)
    }

    /// The canonical extent.
    pub const fn extent(self) -> LocationExtent {
        self.0
    }

    /// An extent that encloses either of two possible accesses at the same pointer.
    pub fn union_with(self, other: Self) -> Self {
        use LocationExtent::{AfterPointer, BeforeOrAfterPointer, Exact, UpperBound};

        if self == other {
            return self;
        }
        let fixed_bound = |extent| match extent {
            Exact(size) => size.fixed_value(),
            UpperBound(bytes) => Some(bytes),
            AfterPointer | BeforeOrAfterPointer => None,
        };
        match (self.0, other.0) {
            (BeforeOrAfterPointer, _) | (_, BeforeOrAfterPointer) => {
                Self::before_or_after_pointer()
            }
            (left, right) => match (fixed_bound(left), fixed_bound(right)) {
                (Some(left), Some(right)) => Self::upper_bound(TypeSize::fixed(left.max(right))),
                _ => Self::after_pointer(),
            },
        }
    }
}
