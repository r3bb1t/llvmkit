//! Sealed markers for fixed, scalable, and runtime vector lane counts.
//!
//! The vector analog of [`int_width`](crate::int_width): where that
//! module encodes an integer's bit-width in the type system, this one
//! encodes a vector's lane count. An `N`-lane vector marked
//! [`Len<N>`] is a different type from an `M`-lane vector marked
//! [`Len<M>`], so mixing them at a builder call site is a compile error
//! rather than a runtime shape mismatch.
//!
//! Lane counts are [`NonZeroU32`] (mirroring `VectorType::getNumElements`'s
//! `ElementCount` count, a 32-bit unsigned quantity that
//! `FixedVectorType::get` asserts is not zero). A `Len<0>` or `ScalableLen<0>`
//! can be named, but asking either for its count does not compile:
//! [`VecLen::static_count`] goes through [`lanes`].
//! The sibling [`array_len`](crate::array_len)
//! marker uses `u64` because `ArrayType` lengths are 64-bit and may be zero;
//! the two families are deliberately kept distinct so a single trait is not
//! asked to be both.
//!
//! Parsed `.ll` whose lane count is not statically known lands in
//! [`LenDyn`] until the consumer narrows it.
//!
//! The trait is **sealed** — the set of length markers is closed, not
//! an extension point.

use core::fmt;
use core::num::NonZeroU32;

use super::r#type::ElementCount;
use super::type_components::lanes;

/// Sealed marker trait for vector lane counts.
///
/// The lane-count analog of [`IntWidth`](crate::IntWidth).
pub trait VecLen: sealed::Sealed + Copy + 'static + fmt::Debug {
    /// Known lane count and scalability, or `None` for [`LenDyn`].
    fn static_count() -> Option<ElementCount>;

    /// Exact fixed lane count, when known from the marker.
    #[inline]
    fn static_len() -> Option<NonZeroU32> {
        Self::static_count()
            .filter(|count| !count.is_scalable())
            .map(ElementCount::known_min)
    }
}

/// Const-generic marker for a statically known lane count. Analog of
/// [`Width<N>`](crate::Width).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Len<const N: u32>;
impl<const N: u32> VecLen for Len<N> {
    #[inline]
    fn static_count() -> Option<ElementCount> {
        Some(ElementCount {
            min: Self::STATIC_LEN,
            scalable: false,
        })
    }
}

/// Lane count for a vector whose length is `vscale * MIN`.
/// `MIN` must be nonzero. Use [`VecLen::static_count`] to read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScalableLen<const MIN: u32>;
impl<const MIN: u32> VecLen for ScalableLen<MIN> {
    #[inline]
    fn static_count() -> Option<ElementCount> {
        Some(ElementCount {
            min: lanes::<MIN>(),
            scalable: true,
        })
    }
}

/// Lane-count-erased marker. The handle still tracks its lane count as
/// runtime data; this marker only signals "the type system does not
/// know how many lanes." Analog of [`IntDyn`](crate::IntDyn).
///
/// Used by parsed IR (where the source-level lane count is whatever the
/// `.ll` says) and by APIs that genuinely cannot be statically typed.
/// Distinct from [`crate::array_len::ArrLenDyn`] — the vector and array
/// sides each carry their own erasure marker so trait coherence stays
/// sane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LenDyn;
impl VecLen for LenDyn {
    #[inline]
    fn static_count() -> Option<ElementCount> {
        None
    }
}

/// Sealed: markers whose exact fixed lane count is known at compile time.
/// Analog of [`StaticIntWidth`](crate::StaticIntWidth).
///
/// A scalable minimum is available via [`VecLen::static_count`] and gives
/// no exact fixed count.
///
/// ```compile_fail,E0277
/// use llvmkit_ir::{ScalableLen, StaticVecLen};
///
/// fn require_fixed<L: StaticVecLen>() {}
/// require_fixed::<ScalableLen<4>>();
/// ```
pub trait StaticVecLen: VecLen {
    /// Lane count at the type level. Usable as `L::STATIC_LEN` in
    /// `const { ... }` assertions to enforce shape-equality at
    /// monomorphisation time. Analog of
    /// [`StaticIntWidth::STATIC_BITS`](crate::StaticIntWidth::STATIC_BITS).
    /// `Len<0>`'s does not compile ([`lanes`]'s message).
    const STATIC_LEN: NonZeroU32;
}
impl<const N: u32> StaticVecLen for Len<N> {
    const STATIC_LEN: NonZeroU32 = lanes::<N>();
}

mod sealed {
    pub trait Sealed {}
    impl<const N: u32> Sealed for super::Len<N> {}
    impl<const MIN: u32> Sealed for super::ScalableLen<MIN> {}
    impl Sealed for super::LenDyn {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn len_reports_static_lane_count() {
        assert_eq!(Len::<4>::static_len().map(NonZeroU32::get), Some(4));
    }

    #[test]
    fn len_dyn_has_no_static_lane_count() {
        assert_eq!(LenDyn::static_len(), None);
    }

    #[test]
    fn static_vec_len_exposes_const() {
        assert_eq!(<Len<4> as StaticVecLen>::STATIC_LEN.get(), 4);
    }
}
