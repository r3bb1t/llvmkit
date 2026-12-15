//! LLVM sizes with distinct units. Fixed and scalable quantities share the
//! representation of `llvm::TypeSize` (`llvm/Support/TypeSize.h`).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Quantity {
    minimum: u64,
    scalable: bool,
}

/// A size in bits. A scalable size multiplies its minimum by the target's
/// runtime vector scale.
///
/// Equality includes scalability. Fixed and scalable sizes have no common
/// ordering, as LLVM's `VectorTypesTest.CrossComparisons` documents.
///
/// ```
/// use llvmkit_ir::BitSize;
///
/// let fixed = BitSize::fixed(64);
/// let scalable = BitSize::scalable(64);
/// assert_eq!(fixed.known_min_value(), scalable.known_min_value());
/// assert_ne!(fixed, scalable);
/// assert_eq!(fixed.fixed_value(), Some(64));
/// assert_eq!(scalable.fixed_value(), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct BitSize(Quantity);

/// A size in bytes. A scalable size multiplies its minimum by the target's
/// runtime vector scale. Equality includes scalability, and there is no
/// ordering across fixed and scalable sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct ByteSize(Quantity);

macro_rules! impl_size {
    ($size:ident) => {
        impl $size {
            /// An exact quantity in this unit. Mirrors `TypeSize::getFixed`.
            #[inline]
            pub const fn fixed(exact: u64) -> Self {
                Self::new(exact, false)
            }

            /// A minimum multiplied by `vscale`. Mirrors `TypeSize::getScalable`.
            #[inline]
            pub const fn scalable(minimum: u64) -> Self {
                Self::new(minimum, true)
            }

            #[inline]
            pub(crate) const fn new(minimum: u64, scalable: bool) -> Self {
                Self(Quantity { minimum, scalable })
            }

            /// The quantity for a fixed size, or the minimum for a scalable size.
            #[inline]
            pub const fn known_min_value(self) -> u64 {
                self.0.minimum
            }

            /// Whether the quantity depends on the target's runtime vector scale.
            #[inline]
            pub const fn is_scalable(self) -> bool {
                self.0.scalable
            }

            /// The exact quantity for a fixed size.
            #[inline]
            pub const fn fixed_value(self) -> Option<u64> {
                if self.is_scalable() {
                    None
                } else {
                    Some(self.known_min_value())
                }
            }

            /// Multiply by a count with llvmkit's saturating size arithmetic.
            #[inline]
            pub(crate) const fn saturating_scaled(self, factor: u64) -> Self {
                Self::new(
                    self.known_min_value().saturating_mul(factor),
                    self.is_scalable(),
                )
            }
        }
    };
}

impl_size!(BitSize);
impl_size!(ByteSize);

impl BitSize {
    /// Convert to bytes if the minimum quantity is a whole number of bytes.
    /// This preserves an exact size at every runtime vector scale.
    #[inline]
    pub const fn exact_bytes(self) -> Option<ByteSize> {
        if self.known_min_value().is_multiple_of(8) {
            Some(ByteSize::new(
                self.known_min_value() / 8,
                self.is_scalable(),
            ))
        } else {
            None
        }
    }

    /// LLVM's `getTypeStoreSize` rounds the minimum size to whole bytes
    /// before application of the runtime vector scale.
    #[inline]
    pub(crate) const fn store_bytes(self) -> ByteSize {
        ByteSize::new(self.known_min_value().div_ceil(8), self.is_scalable())
    }

    /// Mirrors `TypeSize::isKnownGE`. A fixed side is never known to reach
    /// a scalable one, whose runtime size can exceed its minimum.
    #[inline]
    pub(crate) const fn is_known_ge(lhs: Self, rhs: Self) -> bool {
        (lhs.is_scalable() || !rhs.is_scalable()) && lhs.known_min_value() >= rhs.known_min_value()
    }
}

impl ByteSize {
    /// Convert to bits, preserving scalability, with `u64::MAX` as the
    /// saturation bound for unrepresentable quantities.
    #[inline]
    pub const fn saturating_bits(self) -> BitSize {
        BitSize::new(self.known_min_value().saturating_mul(8), self.is_scalable())
    }

    /// Mirrors `TypeSize::operator+=`, with saturating arithmetic. The sum
    /// takes the scalability of the right side unless it is zero.
    #[inline]
    pub(crate) const fn saturating_add(self, other: Self) -> Self {
        Self::new(
            self.known_min_value()
                .saturating_add(other.known_min_value()),
            if other.known_min_value() == 0 {
                self.is_scalable()
            } else {
                other.is_scalable()
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{BitSize, ByteSize};

    /// Mirrors the `static_assert`s of `unittests/Support/TypeSizeTest.cpp` on
    /// `getKnownMinValue` and `operator==`, with `getZero` spelled `fixed(0)`.
    /// `fixed_value` answers `None` where `getFixedValue` asserts.
    #[test]
    fn equality_compares_both_halves() {
        assert_eq!(BitSize::scalable(32).known_min_value(), 32);
        assert_ne!(BitSize::fixed(0), BitSize::scalable(0));
        assert_eq!(BitSize::fixed(8).fixed_value(), Some(8));
        assert_eq!(BitSize::scalable(8).fixed_value(), None);
    }

    /// Mirrors the `static_assert`s of `unittests/Support/TypeSizeTest.cpp` on
    /// `operator+`, which pin that a zero side of either kind takes the other
    /// side's scalability, and the one on `operator*`.
    #[test]
    fn a_sum_takes_the_scalability_of_a_non_zero_right_side() {
        assert_eq!(
            ByteSize::fixed(0).saturating_add(ByteSize::scalable(8)),
            ByteSize::scalable(8)
        );
        assert_eq!(
            ByteSize::scalable(8).saturating_add(ByteSize::fixed(0)),
            ByteSize::scalable(8)
        );
        assert_eq!(
            ByteSize::fixed(8).saturating_add(ByteSize::scalable(0)),
            ByteSize::fixed(8)
        );
        assert_eq!(
            ByteSize::scalable(0).saturating_add(ByteSize::fixed(8)),
            ByteSize::fixed(8)
        );
        assert_eq!(
            ByteSize::fixed(32).saturating_scaled(2),
            ByteSize::fixed(64)
        );
    }

    /// The fixed pair mirrors `unittests/Support/TypeSizeTest.cpp`'s
    /// `static_assert` on `isKnownGE`, which it asks of `ElementCount`, a sibling
    /// of the same `FixedOrScalableQuantity` routine. A fixed side is never
    /// known to reach a scalable one because `vscale` can be large.
    #[test]
    fn a_fixed_size_is_never_known_to_reach_a_scalable_one() {
        assert!(BitSize::is_known_ge(BitSize::fixed(4), BitSize::fixed(4)));
        assert!(!BitSize::is_known_ge(BitSize::fixed(3), BitSize::fixed(4)));
        assert!(BitSize::is_known_ge(
            BitSize::scalable(4),
            BitSize::scalable(4)
        ));
        assert!(!BitSize::is_known_ge(
            BitSize::scalable(3),
            BitSize::scalable(4)
        ));
        assert!(BitSize::is_known_ge(
            BitSize::scalable(4),
            BitSize::fixed(4)
        ));
        assert!(!BitSize::is_known_ge(
            BitSize::fixed(64),
            BitSize::scalable(4)
        ));
    }

    /// llvmkit-specific unit checks for `DataLayout::getTypeStoreSize` and
    /// `DataLayout::getTypeAllocSizeInBits` in `llvm/include/llvm/IR/DataLayout.h`.
    /// The overflow case pins D42's saturation.
    #[test]
    fn conversion_preserves_the_runtime_scale() {
        assert_eq!(BitSize::fixed(36).exact_bytes(), None);
        assert_eq!(BitSize::fixed(36).store_bytes(), ByteSize::fixed(5));
        assert_eq!(BitSize::scalable(36).exact_bytes(), None);
        assert_eq!(BitSize::scalable(36).store_bytes(), ByteSize::scalable(5));
        assert_eq!(
            BitSize::scalable(40).exact_bytes(),
            Some(ByteSize::scalable(5))
        );
        assert_eq!(
            ByteSize::scalable(5).saturating_bits(),
            BitSize::scalable(40)
        );
        assert_eq!(
            ByteSize::scalable(u64::MAX).saturating_bits(),
            BitSize::scalable(u64::MAX)
        );
    }
}
