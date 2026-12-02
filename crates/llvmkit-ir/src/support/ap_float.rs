//! Safe Rust facade for LLVM's `APFloat` semantics.
//!
//! The representation is target-independent bit storage plus semantic helpers
//! for the IR floating kinds currently modeled by llvmkit. Finite binary
//! arithmetic uses `ApInt` significand/exponent math so wide semantics do not
//! narrow through host `f64`; narrower helper-only operations are still ported
//! incrementally.

use crate::support::ap_int::{ApInt, Signedness};
use crate::{IrError, IrResult, TypeKindLabel};
use core::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApFloatSemantics {
    IeeeHalf,
    Bfloat,
    IeeeSingle,
    IeeeDouble,
    IeeeQuad,
    X87DoubleExtended,
    PpcDoubleDouble,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApFloatSign {
    Positive,
    Negative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoundingMode {
    NearestTiesToEven,
    TowardPositive,
    TowardNegative,
    TowardZero,
    NearestTiesToAway,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApFloatNextDirection {
    TowardPositive,
    TowardNegative,
}

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct ApFloatStatus: u8 {
        const OK = 0;
        const INVALID_OP = 0x01;
        const DIV_BY_ZERO = 0x02;
        const OVERFLOW = 0x04;
        const UNDERFLOW = 0x08;
        const INEXACT = 0x10;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApFloatCategory {
    Infinity,
    Nan,
    Normal,
    Zero,
}

/// The base-2 exponent of a floating-point value, or the reason it has none.
///
/// This is the answer [`ApFloat::ilogb`] and [`ApFloat::frexp`] give. Upstream
/// returns a plain `int` from both and steals three of its values as markers —
/// `APFloat::IEK_NaN` is `INT_MIN`, `IEK_Zero` is `INT_MIN + 1`, `IEK_Inf` is
/// `INT_MAX` — so a caller that forgets to test for them goes on to do
/// arithmetic on `INT_MIN`, and the type system cannot tell it apart from a
/// real exponent. Rust has sum types, so the categories are variants and the
/// exponent exists only where it means something.
///
/// The encodings are therefore not interchangeable, and there is deliberately
/// no conversion to upstream's `int`: ported code should match on the variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryExponent {
    /// `floor(log2(|value|))`. Denormals answer with the exponent they would
    /// have had if the format could store it, matching `ilogb`.
    Finite(i32),
    /// The value is a zero, which has no exponent. `ilogb` alone reports this;
    /// `frexp` normalizes a zero to `Finite(0)` the way upstream does.
    Zero,
    /// The value is an infinity.
    Infinity,
    /// The value is a NaN.
    Nan,
}

impl BinaryExponent {
    /// The exponent, if the value had one.
    #[inline]
    pub fn finite(self) -> Option<i32> {
        match self {
            Self::Finite(exponent) => Some(exponent),
            Self::Zero | Self::Infinity | Self::Nan => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApFloatCmpResult {
    LessThan,
    Equal,
    GreaterThan,
    Unordered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LosesInfo {
    No,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Exactness {
    Inexact,
    Exact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NanPayload<'a> {
    Absent,
    Bits(&'a ApInt),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ApFloatRepr {
    Bits(ApInt),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ApFloat {
    semantics: ApFloatSemantics,
    repr: ApFloatRepr,
}

/// The IR type kind a value with these semantics has.
///
/// The seven modeled semantics and the seven floating-point
/// [`TypeKindLabel`]s are in bijection — `FloatType::semantics` is this
/// mapping's inverse, and `ap_float_semantics_and_type_kind_labels_are_inverse`
/// (`crates/llvmkit-ir/tests/ap_float.rs`) pins that. It exists so a
/// semantics mismatch can name the semantics it *received*: `ConstantFP::get`
/// asserts `&V.getSemantics() == &Ty->getFltSemantics()`
/// (`llvm/lib/IR/Constants.cpp`), and llvmkit hardens that assert into an
/// [`IrError::TypeMismatch`] whose `got` has to come from the value rather
/// than from a literal.
impl From<ApFloatSemantics> for TypeKindLabel {
    fn from(semantics: ApFloatSemantics) -> Self {
        match semantics {
            ApFloatSemantics::IeeeHalf => Self::Half,
            ApFloatSemantics::Bfloat => Self::Bfloat,
            ApFloatSemantics::IeeeSingle => Self::Float,
            ApFloatSemantics::IeeeDouble => Self::Double,
            ApFloatSemantics::IeeeQuad => Self::Fp128,
            ApFloatSemantics::X87DoubleExtended => Self::X86Fp80,
            ApFloatSemantics::PpcDoubleDouble => Self::PpcFp128,
        }
    }
}

impl ApFloatSemantics {
    pub fn bit_width(self) -> u32 {
        match self {
            Self::IeeeHalf | Self::Bfloat => 16,
            Self::IeeeSingle => 32,
            Self::IeeeDouble => 64,
            Self::IeeeQuad | Self::PpcDoubleDouble => 128,
            Self::X87DoubleExtended => 80,
        }
    }

    pub fn precision(self) -> u32 {
        match self {
            Self::IeeeHalf => 11,
            Self::Bfloat => 8,
            Self::IeeeSingle => 24,
            Self::IeeeDouble => 53,
            Self::IeeeQuad => 113,
            Self::X87DoubleExtended => 64,
            Self::PpcDoubleDouble => 106,
        }
    }

    /// Largest exponent this format can represent. Mirrors the `maxExponent`
    /// field of the `fltSemantics` table in `APFloat.cpp`.
    ///
    /// `PpcDoubleDouble` is upstream's `semPPCDoubleDouble = {-1, 0, 0, 128}`:
    /// the head/tail pair carries no single exponent range, and upstream
    /// records `-1`/`0` as placeholders rather than a real interval.
    pub fn max_exponent(self) -> i32 {
        match self {
            Self::IeeeHalf => 15,
            Self::Bfloat | Self::IeeeSingle => 127,
            Self::IeeeDouble => 1023,
            Self::IeeeQuad | Self::X87DoubleExtended => 16383,
            Self::PpcDoubleDouble => -1,
        }
    }

    /// Smallest exponent this format can represent. Mirrors the `minExponent`
    /// field of the same table; see [`Self::max_exponent`] on
    /// `PpcDoubleDouble`.
    pub fn min_exponent(self) -> i32 {
        match self {
            Self::IeeeHalf => -14,
            Self::Bfloat | Self::IeeeSingle => -126,
            Self::IeeeDouble => -1022,
            Self::IeeeQuad | Self::X87DoubleExtended => -16382,
            Self::PpcDoubleDouble => 0,
        }
    }

    /// Whether every subnormal of `self` is a normal in `destination`.
    ///
    /// Ports `APFloatBase::isRepresentableAsNormalIn` (`APFloat.cpp`),
    /// including its `FIXME` on the precision test: "probably not accurate but
    /// also shouldn't be a practical concern with existing types".
    pub fn is_representable_as_normal_in(self, destination: Self) -> bool {
        // The exponent range must be *strictly* larger on both ends.
        if self.max_exponent() >= destination.max_exponent()
            || self.min_exponent() <= destination.min_exponent()
        {
            return false;
        }
        // With a long enough significand the result could still be subnormal
        // despite the wider exponent range.
        destination.precision() >= self.precision()
    }
}

impl ApFloat {
    pub fn from_bits(semantics: ApFloatSemantics, bits: &ApInt) -> IrResult<ApFloat> {
        let expected = semantics.bit_width();
        if bits.bit_width() != expected {
            return Err(IrError::OperandWidthMismatch {
                lhs: expected,
                rhs: bits.bit_width(),
            });
        }
        let bits = match semantics {
            ApFloatSemantics::X87DoubleExtended => x87_bits_as_read(bits),
            _ => bits.clone(),
        };
        Ok(Self {
            semantics,
            repr: ApFloatRepr::Bits(bits),
        })
    }

    pub fn to_bits(&self) -> ApInt {
        match &self.repr {
            ApFloatRepr::Bits(bits) => bits.clone(),
        }
    }

    /// Parse a textual float, mirroring `IEEEFloat::convertFromString`
    /// `IEEEFloat::convertFromString`.
    ///
    /// Accepts the three grammars upstream accepts: the specials (`inf`,
    /// `nan`, a signaling `snan`, and either with a payload —
    /// `IEEEFloat::convertFromStringSpecials`), hexadecimal
    /// significands with a mandatory binary exponent (`0x1.fffffep+127` —
    /// `IEEEFloat::convertFromHexadecimalString`), and decimal.
    ///
    /// **Deliberately more permissive than upstream on spelling only.**
    /// `convertFromStringSpecials` is case-sensitive in an idiosyncratic way —
    /// it accepts `inf`, `INFINITY`, and `+Inf` but not `INF` — because it is
    /// written against the spellings LLVM itself emits. llvmkit lowercases
    /// first, so it accepts any casing. That widens the accepted *set*; it
    /// changes no value.
    pub fn from_string(
        semantics: ApFloatSemantics,
        text: &str,
        rounding: RoundingMode,
    ) -> IrResult<(ApFloat, ApFloatStatus)> {
        let lower = text.trim().to_ascii_lowercase();
        if let Some(value) = string_specials(semantics, &lower) {
            return Ok((value, ApFloatStatus::OK));
        }
        let (negative, digits) = match lower.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, lower.strip_prefix('+').unwrap_or(&lower)),
        };
        if let Some(hex) = digits.strip_prefix("0x") {
            return hex_to_semantic_float(semantics, negative, hex, rounding).ok_or(
                IrError::InvalidOperation {
                    message: "APFloat hexadecimal literal could not be parsed",
                },
            );
        }
        if let Some((value, status)) = decimal_to_semantic_float(semantics, &lower, rounding) {
            return Ok((value, status));
        }
        Err(IrError::InvalidOperation {
            message: "APFloat literal could not be parsed",
        })
    }

    #[inline]
    pub fn semantics(&self) -> ApFloatSemantics {
        self.semantics
    }

    pub fn zero(semantics: ApFloatSemantics, sign: ApFloatSign) -> ApFloat {
        let bits = match semantics {
            ApFloatSemantics::IeeeHalf | ApFloatSemantics::Bfloat => {
                if matches!(sign, ApFloatSign::Negative) {
                    0x8000
                } else {
                    0
                }
            }
            ApFloatSemantics::IeeeSingle => u64::from(if matches!(sign, ApFloatSign::Negative) {
                0x8000_0000u32
            } else {
                0
            }),
            ApFloatSemantics::IeeeDouble => {
                if matches!(sign, ApFloatSign::Negative) {
                    0x8000_0000_0000_0000
                } else {
                    0
                }
            }
            ApFloatSemantics::IeeeQuad | ApFloatSemantics::PpcDoubleDouble => 0,
            ApFloatSemantics::X87DoubleExtended => 0,
        };
        let mut words = vec![bits];
        if matches!(sign, ApFloatSign::Negative) && semantics.bit_width() > 64 {
            words = vec![0, 1u64 << ((semantics.bit_width() - 1) - 64)];
        }
        Self::from_bits_unchecked(semantics, &words)
    }

    pub fn one(semantics: ApFloatSemantics, sign: ApFloatSign) -> ApFloat {
        let mut value = match semantics {
            ApFloatSemantics::IeeeHalf => Self::from_bits_unchecked(semantics, &[0x3c00]),
            ApFloatSemantics::Bfloat => Self::from_bits_unchecked(semantics, &[0x3f80]),
            ApFloatSemantics::IeeeSingle => Self::from_bits_unchecked(semantics, &[0x3f80_0000]),
            ApFloatSemantics::IeeeDouble => {
                Self::from_bits_unchecked(semantics, &[0x3ff0_0000_0000_0000])
            }
            ApFloatSemantics::IeeeQuad => {
                Self::from_bits_unchecked(semantics, &[0, 0x3fff_0000_0000_0000])
            }
            ApFloatSemantics::X87DoubleExtended => {
                Self::from_bits_unchecked(semantics, &[0x8000_0000_0000_0000, 0x3fff])
            }
            ApFloatSemantics::PpcDoubleDouble => {
                Self::from_bits_unchecked(semantics, &[0, 0x3ff0_0000_0000_0000])
            }
        };
        if matches!(sign, ApFloatSign::Negative) {
            value = value.change_sign();
        }
        value
    }

    pub fn inf(semantics: ApFloatSemantics, sign: ApFloatSign) -> ApFloat {
        let mut value = match semantics {
            ApFloatSemantics::IeeeHalf => Self::from_bits_unchecked(semantics, &[0x7c00]),
            ApFloatSemantics::Bfloat => Self::from_bits_unchecked(semantics, &[0x7f80]),
            ApFloatSemantics::IeeeSingle => Self::from_bits_unchecked(semantics, &[0x7f80_0000]),
            ApFloatSemantics::IeeeDouble => {
                Self::from_bits_unchecked(semantics, &[0x7ff0_0000_0000_0000])
            }
            ApFloatSemantics::IeeeQuad => {
                Self::from_bits_unchecked(semantics, &[0, 0x7fff_0000_0000_0000])
            }
            ApFloatSemantics::X87DoubleExtended => {
                Self::from_bits_unchecked(semantics, &[0x8000_0000_0000_0000, 0x7fff])
            }
            ApFloatSemantics::PpcDoubleDouble => {
                Self::from_bits_unchecked(semantics, &[0, 0x7ff0_0000_0000_0000])
            }
        };
        if matches!(sign, ApFloatSign::Negative) {
            value = value.change_sign();
        }
        positive_ppc_residual(value)
    }

    pub fn qnan(
        semantics: ApFloatSemantics,
        sign: ApFloatSign,
        payload: NanPayload<'_>,
    ) -> ApFloat {
        Self::nan(semantics, sign, payload, false)
    }

    pub fn snan(
        semantics: ApFloatSemantics,
        sign: ApFloatSign,
        payload: NanPayload<'_>,
    ) -> ApFloat {
        Self::nan(semantics, sign, payload, true)
    }

    pub fn largest(semantics: ApFloatSemantics, sign: ApFloatSign) -> ApFloat {
        let mut value = match semantics {
            ApFloatSemantics::IeeeHalf => Self::from_bits_unchecked(semantics, &[0x7bff]),
            ApFloatSemantics::Bfloat => Self::from_bits_unchecked(semantics, &[0x7f7f]),
            ApFloatSemantics::IeeeSingle => Self::from_bits_unchecked(semantics, &[0x7f7f_ffff]),
            ApFloatSemantics::IeeeDouble => {
                Self::from_bits_unchecked(semantics, &[0x7fef_ffff_ffff_ffff])
            }
            ApFloatSemantics::IeeeQuad => {
                Self::from_bits_unchecked(semantics, &[u64::MAX, 0x7ffe_ffff_ffff_ffff])
            }
            ApFloatSemantics::X87DoubleExtended => {
                Self::from_bits_unchecked(semantics, &[u64::MAX, 0x7ffe])
            }
            ApFloatSemantics::PpcDoubleDouble => Self::from_bits_unchecked(
                semantics,
                &[0x7c8f_ffff_ffff_fffe, 0x7fef_ffff_ffff_ffff],
            ),
        };
        if matches!(sign, ApFloatSign::Negative) {
            value = value.change_sign();
        }
        value
    }

    pub fn smallest(semantics: ApFloatSemantics, sign: ApFloatSign) -> ApFloat {
        let mut value = match semantics {
            ApFloatSemantics::PpcDoubleDouble => Self::from_bits_unchecked(semantics, &[0, 1]),
            _ => Self::from_bits_unchecked(semantics, &[1]),
        };
        if matches!(sign, ApFloatSign::Negative) {
            value = value.change_sign();
        }
        positive_ppc_residual(value)
    }

    pub fn smallest_normalized(semantics: ApFloatSemantics, sign: ApFloatSign) -> ApFloat {
        let mut value = match semantics {
            ApFloatSemantics::IeeeHalf => Self::from_bits_unchecked(semantics, &[0x0400]),
            ApFloatSemantics::Bfloat => Self::from_bits_unchecked(semantics, &[0x0080]),
            ApFloatSemantics::IeeeSingle => Self::from_bits_unchecked(semantics, &[0x0080_0000]),
            ApFloatSemantics::IeeeDouble => {
                Self::from_bits_unchecked(semantics, &[0x0010_0000_0000_0000])
            }
            ApFloatSemantics::IeeeQuad => {
                Self::from_bits_unchecked(semantics, &[0, 0x0001_0000_0000_0000])
            }
            ApFloatSemantics::X87DoubleExtended => {
                Self::from_bits_unchecked(semantics, &[0x8000_0000_0000_0000, 1])
            }
            ApFloatSemantics::PpcDoubleDouble => {
                Self::from_bits_unchecked(semantics, &[0, 0x0360_0000_0000_0000])
            }
        };
        if matches!(sign, ApFloatSign::Negative) {
            value = value.change_sign();
        }
        positive_ppc_residual(value)
    }

    pub fn add(&self, rhs: &ApFloat, rounding: RoundingMode) -> (ApFloat, ApFloatStatus) {
        self.binary_arithmetic(rhs, rounding, FiniteBinaryOp::Add)
    }

    pub fn subtract(&self, rhs: &ApFloat, rounding: RoundingMode) -> (ApFloat, ApFloatStatus) {
        self.binary_arithmetic(rhs, rounding, FiniteBinaryOp::Subtract)
    }

    pub fn multiply(&self, rhs: &ApFloat, rounding: RoundingMode) -> (ApFloat, ApFloatStatus) {
        self.binary_arithmetic(rhs, rounding, FiniteBinaryOp::Multiply)
    }

    pub fn divide(&self, rhs: &ApFloat, rounding: RoundingMode) -> (ApFloat, ApFloatStatus) {
        self.binary_arithmetic(rhs, rounding, FiniteBinaryOp::Divide)
    }

    pub fn remainder(&self, rhs: &ApFloat) -> (ApFloat, ApFloatStatus) {
        self.binary_arithmetic(
            rhs,
            RoundingMode::NearestTiesToEven,
            FiniteBinaryOp::Remainder,
        )
    }

    pub fn modulo(&self, rhs: &ApFloat) -> (ApFloat, ApFloatStatus) {
        self.binary_arithmetic(rhs, RoundingMode::NearestTiesToEven, FiniteBinaryOp::Modulo)
    }

    pub fn fused_multiply_add(
        &self,
        multiplicand: &ApFloat,
        addend: &ApFloat,
        rounding: RoundingMode,
    ) -> (ApFloat, ApFloatStatus) {
        if self.semantics != multiplicand.semantics || self.semantics != addend.semantics {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        }
        if let Some(result) = special_fma_result(self, multiplicand, addend, rounding) {
            return result;
        }
        let Some(lhs) = self.binary_components() else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        let Some(rhs) = multiplicand.binary_components() else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        let Some(add) = addend.binary_components() else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        finite_fused_multiply_add(self.semantics, &lhs, &rhs, &add, rounding)
            .unwrap_or_else(|| (self.clone(), ApFloatStatus::INVALID_OP))
    }

    pub fn round_to_integral(&self, rounding: RoundingMode) -> (ApFloat, ApFloatStatus) {
        if self.is_nan() {
            let status = if self.is_signaling() {
                ApFloatStatus::INVALID_OP
            } else {
                ApFloatStatus::OK
            };
            return (self.make_quiet(), status);
        }
        if self.is_infinity() || self.is_zero() {
            return (self.clone(), ApFloatStatus::OK);
        }
        let Some(components) = self.binary_components() else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        let Some(scale) = component_scale(&components) else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        if scale >= 0 {
            if matches!(self.semantics, ApFloatSemantics::PpcDoubleDouble) {
                return encode_binary_scaled(
                    self.semantics,
                    components.negative,
                    components.magnitude.clone(),
                    scale,
                    rounding,
                )
                .unwrap_or_else(|| (self.clone(), ApFloatStatus::INVALID_OP));
            }
            return (self.clone(), ApFloatStatus::OK);
        }
        let (magnitude, exact) = round_power_of_two_div(
            &components.magnitude,
            scale.unsigned_abs(),
            rounding,
            components.negative,
        );
        let Some((rounded, mut status)) =
            encode_binary_scaled(self.semantics, components.negative, magnitude, 0, rounding)
        else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        if matches!(exact, Exactness::Inexact) {
            status.insert(ApFloatStatus::INEXACT);
        }
        (rounded, status)
    }

    /// Ports `APFloat::next`, which dispatches on the semantics:
    /// `DoubleAPFloat::next` for a `PpcDoubleDouble`, `IEEEFloat::next` for
    /// anything else.
    ///
    /// `IEEEFloat::next` implements only nextUp, because
    /// `nextDown(x) = -nextUp(-x)`: it swaps the sign, computes, and swaps back.
    pub fn next(&self, direction: ApFloatNextDirection) -> (ApFloat, ApFloatStatus) {
        if matches!(self.semantics, ApFloatSemantics::PpcDoubleDouble) {
            return ppc_next(self, direction);
        }
        match direction {
            ApFloatNextDirection::TowardPositive => ieee_next_up(self),
            ApFloatNextDirection::TowardNegative => {
                let (next, status) = ieee_next_up(&self.change_sign());
                (next.change_sign(), status)
            }
        }
    }

    pub fn change_sign(&self) -> ApFloat {
        let sign = if matches!(self.semantics, ApFloatSemantics::PpcDoubleDouble) {
            ApInt::from_words(128, &[0x8000_0000_0000_0000, 0x8000_0000_0000_0000])
        } else {
            ApInt::one_bit_set(self.semantics.bit_width(), self.semantics.bit_width() - 1)
        };
        Self {
            semantics: self.semantics,
            repr: ApFloatRepr::Bits(ApInt::bitxor(&self.to_bits(), &sign)),
        }
    }

    pub fn clear_sign(&self) -> ApFloat {
        if self.is_negative() {
            self.change_sign()
        } else {
            self.clone()
        }
    }

    pub fn copy_sign(&self, sign_source: &ApFloat) -> ApFloat {
        let cleared = self.clear_sign();
        if sign_source.is_negative() {
            cleared.change_sign()
        } else {
            cleared
        }
    }

    /// Quiet a signaling NaN, **preserving its payload and sign**.
    ///
    /// Ports `IEEEFloat::makeQuiet`, which is exactly one
    /// operation — `APInt::tcSetBit(significandParts(), precision - 2)`. It
    /// does not rebuild the value, so the payload survives; that is what makes
    /// `snan123 + 1.0` produce `nan123` rather than a default quiet NaN, as
    /// every `SpecialCaseTests` row in `APFloatTest.cpp` asserts.
    pub fn make_quiet(&self) -> ApFloat {
        if !self.is_nan() || !self.is_signaling() {
            return self.clone();
        }
        let mut bits = self.to_bits();
        bits.set_bit(quiet_bit_index(self.semantics));
        Self::from_bits_unchecked(self.semantics, bits.words())
    }

    /// Convert a NaN to another semantics, carrying its payload.
    ///
    /// Ports the `category == fcNaN` arm of `IEEEFloat::convert`. The
    /// significand is shifted by the precision difference — right on a
    /// truncation, where bits that fall off make the conversion lossy, and
    /// left on an extension — and the result is always *quiet*: upstream
    /// quiets a signaling source explicitly, and a quiet source already
    /// carries its quiet bit through the shift. A signaling source also raises
    /// invalid-op, which is what stops a signaling NaN from becoming an
    /// infinity when a truncation drops every payload bit.
    ///
    /// The reassembly goes back through [`Self::nan`] rather than laying out
    /// bits here, so the payload masking, the quiet bit, and x87's explicit
    /// integer bit all keep exactly one definition.
    fn convert_nan_to(
        &self,
        to_semantics: ApFloatSemantics,
    ) -> (ApFloat, ApFloatStatus, LosesInfo) {
        let signaling = self.is_signaling();
        let sign = sign_from_negative(self.is_negative());
        let (from_shift, from_width) = nan_payload_field(self.semantics);
        let from_precision = nan_significand_precision(self.semantics);
        let to_precision = nan_significand_precision(to_semantics);

        let width = self.semantics.bit_width().max(to_semantics.bit_width());
        let significand = self
            .to_bits()
            .zext_or_trunc(width)
            .checked_lshr(from_shift)
            .unwrap_or_else(|| ApInt::zero(width))
            .bitand(&ApInt::low_bits_set(width, from_width));

        let shift = i64::from(to_precision) - i64::from(from_precision);
        let (payload, lost) = if shift < 0 {
            let drop = u32::try_from(-shift).unwrap_or(width);
            let dropped = significand.bitand(&ApInt::low_bits_set(width, drop));
            (
                significand
                    .checked_lshr(drop)
                    .unwrap_or_else(|| ApInt::zero(width)),
                !dropped.is_zero(),
            )
        } else {
            let grow = u32::try_from(shift).unwrap_or(0);
            (
                significand
                    .checked_shl(grow)
                    .unwrap_or_else(|| ApInt::zero(width)),
                false,
            )
        };

        let status = if signaling {
            ApFloatStatus::INVALID_OP
        } else {
            ApFloatStatus::OK
        };
        let loses = if lost { LosesInfo::Yes } else { LosesInfo::No };
        (
            Self::nan(to_semantics, sign, NanPayload::Bits(&payload), false),
            status,
            loses,
        )
    }

    pub fn convert(
        &self,
        to_semantics: ApFloatSemantics,
        rounding: RoundingMode,
    ) -> (ApFloat, ApFloatStatus, LosesInfo) {
        let (value, status) = if self.semantics == to_semantics {
            (self.clone(), ApFloatStatus::OK)
        } else if self.is_zero() {
            (
                Self::zero(to_semantics, sign_from_negative(self.is_negative())),
                ApFloatStatus::OK,
            )
        } else if self.is_infinity() {
            (
                Self::inf(to_semantics, sign_from_negative(self.is_negative())),
                ApFloatStatus::OK,
            )
        } else if self.is_nan() {
            return self.convert_nan_to(to_semantics);
        } else if matches!(self.semantics, ApFloatSemantics::PpcDoubleDouble) {
            convert_ppc_double_double(self, to_semantics, rounding)
                .unwrap_or_else(|| (self.clone(), ApFloatStatus::INVALID_OP))
        } else {
            let Some(components) = self.binary_components() else {
                return (self.clone(), ApFloatStatus::INVALID_OP, LosesInfo::Yes);
            };
            let Some(scale) = component_scale(&components) else {
                return (self.clone(), ApFloatStatus::INVALID_OP, LosesInfo::Yes);
            };
            encode_binary_scaled(
                to_semantics,
                components.negative,
                components.magnitude,
                scale,
                rounding,
            )
            .unwrap_or_else(|| (self.clone(), ApFloatStatus::INVALID_OP))
        };
        let loses = if status
            .intersects(ApFloatStatus::INEXACT | ApFloatStatus::OVERFLOW | ApFloatStatus::UNDERFLOW)
        {
            LosesInfo::Yes
        } else {
            LosesInfo::No
        };
        (value, status, loses)
    }

    /// Convert to an integer of `width` bits.
    ///
    /// Ports `IEEEFloat::convertToInteger`, **including its saturating tail**:
    /// when the conversion fails, the destination is not left unspecified but
    /// filled with the type's extreme — zero for a NaN, otherwise the minimum
    /// or maximum according to the sign. A `double` of `32` converted to `u5`
    /// therefore yields `31`, not `0`.
    pub fn convert_to_integer(
        &self,
        width: u32,
        signedness: Signedness,
        rounding: RoundingMode,
    ) -> (ApInt, ApFloatStatus, Exactness) {
        let (value, status, exact) =
            self.convert_to_integer_unsaturated(width, signedness, rounding);
        if status.contains(ApFloatStatus::INVALID_OP) {
            return (self.saturated_integer(width, signedness), status, exact);
        }
        (value, status, exact)
    }

    /// The `fs == opInvalidOp` tail of `IEEEFloat::convertToInteger`: set the
    /// low `bits` bits, then move the single sign bit up for a negative
    /// signed result.
    fn saturated_integer(&self, width: u32, signedness: Signedness) -> ApInt {
        let is_signed = matches!(signedness, Signedness::Signed);
        if self.is_nan() || width == 0 {
            return ApInt::zero(width);
        }
        let bits = if self.is_negative() {
            u32::from(is_signed)
        } else {
            width.saturating_sub(u32::from(is_signed))
        };
        let value = ApInt::low_bits_set(width, bits);
        if self.is_negative() && is_signed {
            return value
                .checked_shl(width - 1)
                .unwrap_or_else(|| ApInt::zero(width));
        }
        value
    }

    fn convert_to_integer_unsaturated(
        &self,
        width: u32,
        signedness: Signedness,
        rounding: RoundingMode,
    ) -> (ApInt, ApFloatStatus, Exactness) {
        if self.is_nan() || self.is_infinity() {
            return (
                ApInt::zero(width),
                ApFloatStatus::INVALID_OP,
                Exactness::Inexact,
            );
        }
        if let Some(result) = self.convert_ppc_double_double_to_integer(width, signedness, rounding)
        {
            return result;
        }
        if let Some(result) = self.convert_binary_float_to_integer(width, signedness, rounding) {
            return result;
        }
        (
            ApInt::zero(width),
            ApFloatStatus::INVALID_OP,
            Exactness::Inexact,
        )
    }

    fn convert_binary_float_to_integer(
        &self,
        width: u32,
        signedness: Signedness,
        rounding: RoundingMode,
    ) -> Option<(ApInt, ApFloatStatus, Exactness)> {
        let components = self.binary_components()?;
        if components.magnitude.is_zero() {
            return Some((ApInt::zero(width), ApFloatStatus::OK, Exactness::Exact));
        }
        let shift = components
            .exponent
            .checked_sub(i32::try_from(components.precision.checked_sub(1)?).ok()?)?;
        let work_width = components
            .magnitude
            .active_bits()
            .max(width)
            .checked_add(shift.unsigned_abs())?
            .checked_add(2)?;
        let magnitude = ApInt::from_words(work_width, components.magnitude.words());
        let (mut rounded_magnitude, exact) = if shift >= 0 {
            (
                apint_shl(&magnitude, u32::try_from(shift).ok()?),
                Exactness::Exact,
            )
        } else {
            round_power_of_two_div(
                &magnitude,
                shift.unsigned_abs(),
                rounding,
                components.negative,
            )
        };
        if rounded_magnitude.is_zero() {
            return Some((
                ApInt::zero(width),
                if matches!(exact, Exactness::Exact) {
                    ApFloatStatus::OK
                } else {
                    ApFloatStatus::INEXACT
                },
                exact,
            ));
        }
        if integer_magnitude_out_of_range(
            &rounded_magnitude,
            width,
            signedness,
            components.negative,
        ) {
            return Some((
                ApInt::zero(width),
                ApFloatStatus::INVALID_OP,
                Exactness::Inexact,
            ));
        }
        rounded_magnitude = ApInt::from_words(width, rounded_magnitude.words());
        let int = if matches!(signedness, Signedness::Signed) && components.negative {
            rounded_magnitude.negate()
        } else {
            rounded_magnitude
        };
        Some((
            int,
            if matches!(exact, Exactness::Exact) {
                ApFloatStatus::OK
            } else {
                ApFloatStatus::INEXACT
            },
            exact,
        ))
    }

    fn convert_ppc_double_double_to_integer(
        &self,
        width: u32,
        signedness: Signedness,
        rounding: RoundingMode,
    ) -> Option<(ApInt, ApFloatStatus, Exactness)> {
        if !matches!(self.semantics, ApFloatSemantics::PpcDoubleDouble) {
            return None;
        }
        let bits = self.to_bits();
        let words = bits.words();
        let low = ppc_double_component(words.first().copied().unwrap_or(0))?;
        let high = ppc_double_component(words.get(1).copied().unwrap_or(0))?;
        let mut min_scale: Option<i32> = None;
        for component in [high.as_ref(), low.as_ref()].into_iter().flatten() {
            let scale = component_scale(component)?;
            min_scale = Some(min_scale.map_or(scale, |current| current.min(scale)));
        }
        let Some(min_scale) = min_scale else {
            return Some((ApInt::zero(width), ApFloatStatus::OK, Exactness::Exact));
        };

        let mut work_width = width.max(1).checked_add(2)?;
        for component in [high.as_ref(), low.as_ref()].into_iter().flatten() {
            let scale = component_scale(component)?;
            let shift = u32::try_from(scale.checked_sub(min_scale)?).ok()?;
            let term_width = component
                .magnitude
                .active_bits()
                .checked_add(shift)?
                .checked_add(2)?;
            work_width = work_width.max(term_width);
        }

        let mut positive = ApInt::zero(work_width);
        let mut negative = ApInt::zero(work_width);
        for component in [high.as_ref(), low.as_ref()].into_iter().flatten() {
            let scale = component_scale(component)?;
            let shift = u32::try_from(scale.checked_sub(min_scale)?).ok()?;
            let magnitude = component.magnitude.zext_or_trunc(work_width);
            let term = if shift == 0 {
                magnitude
            } else {
                magnitude.checked_shl(shift)?
            };
            if component.negative {
                negative = negative.wrapping_add(&term);
            } else {
                positive = positive.wrapping_add(&term);
            }
        }

        let (result_negative, magnitude) = if positive.uge(&negative) {
            (false, positive.wrapping_sub(&negative))
        } else {
            (true, negative.wrapping_sub(&positive))
        };
        if magnitude.is_zero() {
            return Some((ApInt::zero(width), ApFloatStatus::OK, Exactness::Exact));
        }
        let (mut rounded_magnitude, exact) = if min_scale >= 0 {
            let shift = u32::try_from(min_scale).ok()?;
            let shifted_width = magnitude
                .active_bits()
                .max(width)
                .checked_add(shift)?
                .checked_add(2)?;
            let magnitude = magnitude.zext_or_trunc(shifted_width);
            let shifted = if shift == 0 {
                magnitude
            } else {
                magnitude.checked_shl(shift)?
            };
            (shifted, Exactness::Exact)
        } else {
            round_power_of_two_div(
                &magnitude,
                min_scale.unsigned_abs(),
                rounding,
                result_negative,
            )
        };
        if rounded_magnitude.is_zero() {
            return Some((
                ApInt::zero(width),
                if matches!(exact, Exactness::Exact) {
                    ApFloatStatus::OK
                } else {
                    ApFloatStatus::INEXACT
                },
                exact,
            ));
        }
        if integer_magnitude_out_of_range(&rounded_magnitude, width, signedness, result_negative) {
            return Some((
                ApInt::zero(width),
                ApFloatStatus::INVALID_OP,
                Exactness::Inexact,
            ));
        }
        rounded_magnitude = ApInt::from_words(width, rounded_magnitude.words());
        let int = if matches!(signedness, Signedness::Signed) && result_negative {
            rounded_magnitude.negate()
        } else {
            rounded_magnitude
        };
        Some((
            int,
            if matches!(exact, Exactness::Exact) {
                ApFloatStatus::OK
            } else {
                ApFloatStatus::INEXACT
            },
            exact,
        ))
    }

    fn binary_components(&self) -> Option<BinaryFloatComponents> {
        if self.is_zero() || self.is_nan() || self.is_infinity() {
            return None;
        }
        let bits = self.to_bits();
        let negative = self.is_negative();
        match self.semantics {
            ApFloatSemantics::IeeeHalf
            | ApFloatSemantics::Bfloat
            | ApFloatSemantics::IeeeSingle
            | ApFloatSemantics::IeeeDouble
            | ApFloatSemantics::IeeeQuad => {
                let (exp_lo, exp_bits) = exponent_layout(self.semantics);
                let raw_exp = extract_bits_u64(&bits, exp_lo, exp_bits);
                let precision = self.semantics.precision();
                let fraction_bits = precision.checked_sub(1)?;
                let fraction = low_u128_from_apint(&bits) & low_bits_mask(fraction_bits);
                if raw_exp == 0 && fraction == 0 {
                    return None;
                }
                let significand = if raw_exp == 0 {
                    fraction
                } else {
                    1u128.checked_shl(fraction_bits)? | fraction
                };
                let exponent = if raw_exp == 0 {
                    1i32.checked_sub(exponent_bias(self.semantics)?)?
                } else {
                    i32::try_from(raw_exp).ok()? - exponent_bias(self.semantics)?
                };
                Some(BinaryFloatComponents {
                    negative,
                    exponent,
                    precision,
                    magnitude: apint_from_u128_with_width(precision, significand),
                })
            }
            ApFloatSemantics::X87DoubleExtended => {
                let words = bits.words();
                let raw_exp = words.get(1).copied().unwrap_or(0) & 0x7fff;
                let magnitude = ApInt::from_words(64, &[words.first().copied().unwrap_or(0)]);
                if raw_exp == 0 && magnitude.is_zero() {
                    return None;
                }
                let exponent = if raw_exp == 0 {
                    1 - 16383
                } else {
                    i32::try_from(raw_exp).ok()? - 16383
                };
                Some(BinaryFloatComponents {
                    negative,
                    exponent,
                    precision: 64,
                    magnitude,
                })
            }
            ApFloatSemantics::PpcDoubleDouble => ppc_double_double_components(self),
        }
    }

    pub fn convert_from_ap_int(
        semantics: ApFloatSemantics,
        input: &ApInt,
        signedness: Signedness,
        rounding: RoundingMode,
    ) -> (ApFloat, ApFloatStatus) {
        let negative = matches!(signedness, Signedness::Signed) && input.is_negative();
        let magnitude = if negative {
            input.negate()
        } else {
            input.clone()
        };
        if magnitude.is_zero() {
            return (
                ApFloat::zero(semantics, sign_from_negative(negative)),
                ApFloatStatus::OK,
            );
        }
        encode_binary_scaled(semantics, negative, magnitude, 0, rounding).unwrap_or_else(|| {
            (
                ApFloat::zero(semantics, ApFloatSign::Positive),
                ApFloatStatus::INVALID_OP,
            )
        })
    }

    pub fn compare(&self, rhs: &ApFloat) -> ApFloatCmpResult {
        if self.is_nan() || rhs.is_nan() || self.semantics != rhs.semantics {
            return ApFloatCmpResult::Unordered;
        }
        if matches!(self.semantics, ApFloatSemantics::PpcDoubleDouble) {
            return match compare_ppc_double_double(self, rhs) {
                Some(Ordering::Less) => ApFloatCmpResult::LessThan,
                Some(Ordering::Equal) => ApFloatCmpResult::Equal,
                Some(Ordering::Greater) => ApFloatCmpResult::GreaterThan,
                None => ApFloatCmpResult::Unordered,
            };
        }
        if self.is_zero() && rhs.is_zero() {
            return ApFloatCmpResult::Equal;
        }
        let lhs_negative = self.is_negative();
        let rhs_negative = rhs.is_negative();
        if lhs_negative != rhs_negative {
            return if lhs_negative {
                ApFloatCmpResult::LessThan
            } else {
                ApFloatCmpResult::GreaterThan
            };
        }
        let Some(ordering) = float_abs_cmp(self, rhs) else {
            return ApFloatCmpResult::Unordered;
        };
        let ordering = if lhs_negative {
            ordering.reverse()
        } else {
            ordering
        };
        match ordering {
            Ordering::Less => ApFloatCmpResult::LessThan,
            Ordering::Equal => ApFloatCmpResult::Equal,
            Ordering::Greater => ApFloatCmpResult::GreaterThan,
        }
    }

    #[inline]
    pub fn bitwise_is_equal(&self, rhs: &ApFloat) -> bool {
        self.semantics == rhs.semantics && self.to_bits().eq_ap_int(&rhs.to_bits())
    }

    #[inline]
    pub fn is_exactly_value_f64(&self, value: f64) -> bool {
        self.to_f64_value() == value
    }

    #[inline]
    pub fn is_zero(&self) -> bool {
        self.category() == ApFloatCategory::Zero
    }

    #[inline]
    pub fn is_infinity(&self) -> bool {
        self.category() == ApFloatCategory::Infinity
    }

    #[inline]
    pub fn is_nan(&self) -> bool {
        self.category() == ApFloatCategory::Nan
    }

    #[inline]
    pub fn is_negative(&self) -> bool {
        self.to_bits().bit(self.semantics.bit_width() - 1)
    }

    pub fn is_denormal(&self) -> bool {
        if matches!(self.semantics, ApFloatSemantics::PpcDoubleDouble) {
            return ppc_is_denormal(self);
        }
        let bits = self.to_bits();
        let (exp_lo, exp_bits) = exponent_layout(self.semantics);
        if exp_bits == 0 {
            return false;
        }
        let exp = extract_bits_u64(&bits, exp_lo, exp_bits);
        exp == 0 && !self.is_zero()
    }

    pub fn is_signaling(&self) -> bool {
        if !self.is_nan() {
            return false;
        }
        let quiet_bit = quiet_nan_bit(self.semantics);
        quiet_bit != 0 && !self.to_bits().bit(quiet_bit)
    }

    #[inline]
    pub fn is_normal(&self) -> bool {
        self.category() == ApFloatCategory::Normal && !self.is_denormal()
    }

    #[inline]
    pub fn is_finite(&self) -> bool {
        matches!(
            self.category(),
            ApFloatCategory::Normal | ApFloatCategory::Zero
        )
    }

    pub fn category(&self) -> ApFloatCategory {
        if matches!(self.semantics, ApFloatSemantics::PpcDoubleDouble) {
            return ppc_high_float(self).category();
        }
        let bits = self.to_bits();
        let (exp_lo, exp_bits) = exponent_layout(self.semantics);
        let frac_bits = fraction_bits(self.semantics);
        if exp_bits == 0 {
            return if bits.is_zero() {
                ApFloatCategory::Zero
            } else {
                ApFloatCategory::Normal
            };
        }
        let exp = extract_bits_u64(&bits, exp_lo, exp_bits);
        let exp_all_ones = if exp_bits >= 64 {
            u64::MAX
        } else {
            (1u64 << exp_bits) - 1
        };
        let frac_nonzero = has_fraction_bits(&bits, frac_bits);
        if exp == 0 {
            if frac_nonzero {
                ApFloatCategory::Normal
            } else {
                ApFloatCategory::Zero
            }
        } else if exp == exp_all_ones {
            // `initFromF80LongDoubleAPInt`: x87 keeps its integer bit, and only
            // the significand `0x8000000000000000` is an infinity.
            let x87_no_integer_bit =
                matches!(self.semantics, ApFloatSemantics::X87DoubleExtended) && !bits.bit(63);
            if frac_nonzero || x87_no_integer_bit {
                ApFloatCategory::Nan
            } else {
                ApFloatCategory::Infinity
            }
        } else {
            ApFloatCategory::Normal
        }
    }

    #[inline]
    pub fn is_non_zero(&self) -> bool {
        !self.is_zero()
    }

    #[inline]
    pub fn is_finite_non_zero(&self) -> bool {
        self.is_finite() && !self.is_zero()
    }

    #[inline]
    pub fn is_pos_zero(&self) -> bool {
        self.is_zero() && !self.is_negative()
    }

    #[inline]
    pub fn is_neg_zero(&self) -> bool {
        self.is_zero() && self.is_negative()
    }

    #[inline]
    pub fn is_pos_infinity(&self) -> bool {
        self.is_infinity() && !self.is_negative()
    }

    #[inline]
    pub fn is_neg_infinity(&self) -> bool {
        self.is_infinity() && self.is_negative()
    }

    #[inline]
    pub fn is_smallest(&self) -> bool {
        self.bitwise_is_equal(&Self::smallest(
            self.semantics,
            if self.is_negative() {
                ApFloatSign::Negative
            } else {
                ApFloatSign::Positive
            },
        ))
    }

    #[inline]
    pub fn is_largest(&self) -> bool {
        self.bitwise_is_equal(&Self::largest(
            self.semantics,
            if self.is_negative() {
                ApFloatSign::Negative
            } else {
                ApFloatSign::Positive
            },
        ))
    }

    /// Whether this is the smallest *normal* magnitude for its semantics.
    ///
    /// Ports both upstream implementations, which agree in effect:
    /// `IEEEFloat::isSmallestNormalized` checks "normal, minimum exponent,
    /// significand all zeros except the implicit MSB", while
    /// `DoubleAPFloat::isSmallestNormalized` builds the reference value and
    /// asks `compare(...) == cmpEqual`. The numeric comparison is used here
    /// because it is the one that is right for **both**: for `PpcDoubleDouble`
    /// a bitwise test would additionally demand the residual's *sign*, and a
    /// `(smallest normal, -0.0)` pair is smallest-normalized upstream.
    #[inline]
    pub fn is_smallest_normalized(&self) -> bool {
        self.is_finite_non_zero()
            && self.compare(&Self::smallest_normalized(
                self.semantics,
                if self.is_negative() {
                    ApFloatSign::Negative
                } else {
                    ApFloatSign::Positive
                },
            )) == ApFloatCmpResult::Equal
    }

    #[inline]
    pub fn is_integer(&self) -> bool {
        if self.is_zero() {
            return true;
        }
        if !self.is_finite() {
            return false;
        }
        if matches!(self.semantics, ApFloatSemantics::PpcDoubleDouble) {
            let Some((_, status, exact)) = self.convert_ppc_double_double_to_integer(
                2048,
                Signedness::Signed,
                RoundingMode::TowardZero,
            ) else {
                return false;
            };
            return !status.contains(ApFloatStatus::INVALID_OP)
                && matches!(exact, Exactness::Exact);
        }
        self.binary_components()
            .and_then(|components| binary_component_is_integer(&components))
            .unwrap_or(false)
    }

    pub fn exact_inverse(&self) -> Option<ApFloat> {
        if self.is_zero() || self.is_nan() {
            return None;
        }
        if self.is_infinity() {
            return Some(Self::zero(
                self.semantics,
                sign_from_negative(self.is_negative()),
            ));
        }
        let exponent = self.exact_log2_abs()?;
        let scale = exponent.checked_neg()?;
        let (inverse, status) = encode_binary_scaled(
            self.semantics,
            self.is_negative(),
            ApInt::from_words(1, &[1]),
            scale,
            RoundingMode::NearestTiesToEven,
        )?;
        if status == ApFloatStatus::OK {
            Some(inverse)
        } else {
            None
        }
    }

    pub fn exact_log2_abs(&self) -> Option<i32> {
        if !self.is_finite_non_zero() {
            return None;
        }
        let components = self.binary_components()?;
        if !components.magnitude.is_power_of_2() {
            return None;
        }
        let scale = component_scale(&components)?;
        let bit = i32::try_from(components.magnitude.count_trailing_zeros()).ok()?;
        scale.checked_add(bit)
    }

    pub fn exact_log2(&self) -> Option<i32> {
        if self.is_negative() {
            None
        } else {
            self.exact_log2_abs()
        }
    }

    /// The unbiased base-2 exponent — `floor(log2(|self|))` for any finite
    /// non-zero value, including denormals.
    ///
    /// Ports the free function `llvm::ilogb` in `APFloat.cpp`: a normal value
    /// answers with its stored exponent, a denormal is normalized first so its
    /// answer is the exponent it *would* have had, and the three special
    /// categories have no exponent to report. Upstream spells that last part
    /// with sentinel `int`s (`APFloat::IEK_NaN`, `IEK_Zero`, `IEK_Inf`);
    /// [`BinaryExponent`] spells it with variants instead.
    ///
    /// This is **not** `exact_log2_abs`, which this used to delegate to.
    /// `exact_log2_abs` answers `None` unless the value is exactly a power of
    /// two, so every other finite value — and every special — reported `0`:
    /// `ilogb(0x1.ffffffffffffep-1023)` said `0` where upstream says `-1023`,
    /// and `ilogb(inf)` said `0` rather than the infinity sentinel.
    pub fn ilogb(&self) -> BinaryExponent {
        if self.is_nan() {
            return BinaryExponent::Nan;
        }
        if self.is_zero() {
            return BinaryExponent::Zero;
        }
        if self.is_infinity() {
            return BinaryExponent::Infinity;
        }
        let Some(components) = self.binary_components() else {
            return BinaryExponent::Nan;
        };
        let Some(scale) = component_scale(&components) else {
            return BinaryExponent::Nan;
        };
        // `magnitude` is the significand as an integer scaled by `2^scale`, so
        // the position of its most significant set bit carries the rest of the
        // exponent. A finite non-zero value always has one.
        let Some(top_bit) = components.magnitude.active_bits().checked_sub(1) else {
            return BinaryExponent::Zero;
        };
        i32::try_from(top_bit)
            .ok()
            .and_then(|top_bit| scale.checked_add(top_bit))
            .map_or(BinaryExponent::Nan, BinaryExponent::Finite)
    }

    /// Scale by a power of two.
    ///
    /// Ports the free function `llvm::scalbn`, whose last act is
    /// `if (X.isNaN()) X.makeQuiet()` — so a signaling NaN comes back quiet,
    /// with its payload intact.
    pub fn scalbn(&self, exponent: i32, rounding: RoundingMode) -> (ApFloat, ApFloatStatus) {
        if self.is_nan() {
            return (self.make_quiet(), ApFloatStatus::OK);
        }
        if self.is_zero() || self.is_infinity() {
            return (self.clone(), ApFloatStatus::OK);
        }
        let Some(components) = self.binary_components() else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        let Some(scale) =
            component_scale(&components).and_then(|scale| scale.checked_add(exponent))
        else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        encode_binary_scaled(
            self.semantics,
            components.negative,
            components.magnitude,
            scale,
            rounding,
        )
        .unwrap_or_else(|| (self.clone(), ApFloatStatus::INVALID_OP))
    }

    /// Split into a fraction in `[0.5, 1)` and a power-of-two exponent.
    ///
    /// Ports the free function `llvm::frexp`, which opens with
    /// `Exp = ilogb(Val)` and returns early for the two categories that have no
    /// exponent, so those answers reach the caller as [`ilogb`](Self::ilogb)
    /// left them: `Nan` for a NaN — quieted, payload intact — and `Infinity`
    /// for an infinity. A **zero** does not: upstream's
    /// `Exp = Exp == IEK_Zero ? 0 : Exp + 1` normalizes it, so `frexp` answers
    /// `Finite(0)` where `ilogb` answers `Zero`.
    pub fn frexp(&self, rounding: RoundingMode) -> (ApFloat, BinaryExponent, ApFloatStatus) {
        if self.is_nan() {
            return (self.make_quiet(), BinaryExponent::Nan, ApFloatStatus::OK);
        }
        if self.is_infinity() {
            return (self.clone(), BinaryExponent::Infinity, ApFloatStatus::OK);
        }
        let zero_exponent = BinaryExponent::Finite(0);
        if self.is_zero() {
            return (self.clone(), zero_exponent, ApFloatStatus::OK);
        }
        let Some(components) = self.binary_components() else {
            return (self.clone(), zero_exponent, ApFloatStatus::INVALID_OP);
        };
        let Some(scale) = component_scale(&components) else {
            return (self.clone(), zero_exponent, ApFloatStatus::INVALID_OP);
        };
        let Some(active_bits) = i32::try_from(components.magnitude.active_bits()).ok() else {
            return (self.clone(), zero_exponent, ApFloatStatus::INVALID_OP);
        };
        let Some(exponent) = scale.checked_add(active_bits) else {
            return (self.clone(), zero_exponent, ApFloatStatus::INVALID_OP);
        };
        let Some(mantissa_scale) = scale.checked_sub(exponent) else {
            return (self.clone(), zero_exponent, ApFloatStatus::INVALID_OP);
        };
        let (mantissa, status) = encode_binary_scaled(
            self.semantics,
            components.negative,
            components.magnitude,
            mantissa_scale,
            rounding,
        )
        .unwrap_or_else(|| (self.clone(), ApFloatStatus::INVALID_OP));
        (mantissa, BinaryExponent::Finite(exponent), status)
    }

    #[inline]
    pub fn abs(&self) -> ApFloat {
        self.clear_sign()
    }

    #[inline]
    pub fn neg(&self) -> ApFloat {
        self.change_sign()
    }

    /// Ports `IEEEFloat::makeNaN`.
    ///
    /// The order matters and is upstream's: lay the payload into the
    /// significand, mask off the bits above it, then set or clear the quiet
    /// bit — and only if a *signaling* NaN would otherwise have an all-zero
    /// significand (which would make it an infinity, not a NaN) set the next
    /// bit down. Building from a fixed "signaling NaN" bit pattern and OR-ing
    /// the payload in is not the same thing: it leaves that filler bit set
    /// alongside a payload that never needed it, so `snan123` came out as
    /// `0x7FA0007B` where LLVM produces `0x7F80007B`.
    fn nan(
        semantics: ApFloatSemantics,
        sign: ApFloatSign,
        payload: NanPayload<'_>,
        signaling: bool,
    ) -> ApFloat {
        let width = semantics.bit_width();
        let quiet_bit = quiet_bit_index(semantics);
        let (payload_shift, payload_width) = nan_payload_field(semantics);

        let mut significand = match payload {
            NanPayload::Absent => ApInt::zero(width),
            NanPayload::Bits(bits) => {
                let placed = bits
                    .zext_or_trunc(width)
                    .checked_shl(payload_shift)
                    .unwrap_or_else(|| ApInt::zero(width));
                let mask = ApInt::low_bits_set(width, payload_width)
                    .checked_shl(payload_shift)
                    .unwrap_or_else(|| ApInt::zero(width));
                placed.bitand(&mask)
            }
        };

        if signaling {
            significand.clear_bit(quiet_bit);
            if significand.is_zero() {
                significand.set_bit(quiet_bit - 1);
            }
        } else {
            significand.set_bit(quiet_bit);
        }
        if matches!(semantics, ApFloatSemantics::X87DoubleExtended) {
            // x87 stores the leading significand bit explicitly; upstream sets
            // it so the result is a NaN rather than a pseudo-NaN.
            significand.set_bit(quiet_bit + 1);
        }

        let infinity = Self::inf(semantics, ApFloatSign::Positive).to_bits();
        let mut value = Self {
            semantics,
            repr: ApFloatRepr::Bits(ApInt::bitor(&infinity, &significand)),
        };
        if matches!(sign, ApFloatSign::Negative) {
            value = value.change_sign();
        }
        positive_ppc_residual(value)
    }

    fn from_bits_unchecked(semantics: ApFloatSemantics, words: &[u64]) -> ApFloat {
        Self {
            semantics,
            repr: ApFloatRepr::Bits(ApInt::from_words(semantics.bit_width(), words)),
        }
    }

    fn binary_arithmetic(
        &self,
        rhs: &ApFloat,
        rounding: RoundingMode,
        op: FiniteBinaryOp,
    ) -> (ApFloat, ApFloatStatus) {
        if self.semantics != rhs.semantics {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        }
        if let Some(result) = special_binary_result(self, rhs, rounding, op) {
            return result;
        }
        let Some(lhs_components) = self.binary_components() else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        let Some(rhs_components) = rhs.binary_components() else {
            return (self.clone(), ApFloatStatus::INVALID_OP);
        };
        let folded = match op {
            FiniteBinaryOp::Add => finite_add_or_subtract(
                self.semantics,
                &lhs_components,
                &rhs_components,
                rounding,
                MagnitudeOp::Add,
            ),
            FiniteBinaryOp::Subtract => finite_add_or_subtract(
                self.semantics,
                &lhs_components,
                &rhs_components,
                rounding,
                MagnitudeOp::Subtract,
            ),
            FiniteBinaryOp::Multiply => {
                finite_multiply(self.semantics, &lhs_components, &rhs_components, rounding)
            }
            FiniteBinaryOp::Divide => {
                finite_divide(self.semantics, &lhs_components, &rhs_components, rounding)
            }
            FiniteBinaryOp::Remainder => {
                finite_remainder(self.semantics, &lhs_components, &rhs_components)
            }
            FiniteBinaryOp::Modulo => {
                finite_modulo(self.semantics, &lhs_components, &rhs_components)
            }
        };
        match folded {
            Some(result) => result,
            None => (self.clone(), ApFloatStatus::INVALID_OP),
        }
    }

    fn to_f64_value(&self) -> f64 {
        match self.semantics {
            ApFloatSemantics::IeeeSingle => {
                let bits = self.to_bits().try_zext_u64().unwrap_or(0);
                let raw = u32::try_from(bits).unwrap_or(0);
                f64::from(f32::from_bits(raw))
            }
            ApFloatSemantics::IeeeDouble => {
                f64::from_bits(self.to_bits().try_zext_u64().unwrap_or(0))
            }
            ApFloatSemantics::IeeeHalf => {
                half_to_f64(u16::try_from(self.to_bits().try_zext_u64().unwrap_or(0)).unwrap_or(0))
            }
            ApFloatSemantics::Bfloat => {
                let raw = u16::try_from(self.to_bits().try_zext_u64().unwrap_or(0)).unwrap_or(0);
                f64::from(f32::from_bits(u32::from(raw) << 16))
            }
            ApFloatSemantics::IeeeQuad => quad_to_f64(&self.to_bits()),
            ApFloatSemantics::X87DoubleExtended => x87_to_f64(&self.to_bits()),
            ApFloatSemantics::PpcDoubleDouble => {
                let words = self.to_bits();
                f64::from_bits(words.words().get(1).copied().unwrap_or(0))
                    + f64::from_bits(words.words().first().copied().unwrap_or(0))
            }
        }
    }
}

struct BinaryFloatComponents {
    negative: bool,
    exponent: i32,
    precision: u32,
    magnitude: ApInt,
}

// PPC double-double is stored as two IEEE doubles in llvmkit word order
// (low component word first, high component word second), mirroring
// `llvm/lib/Support/APFloat.cpp::DoubleAPFloat::bitcastToAPInt`.
fn ppc_words(value: &ApFloat) -> (u64, u64) {
    let bits = value.to_bits();
    let words = bits.words();
    (
        words.get(1).copied().unwrap_or(0),
        words.first().copied().unwrap_or(0),
    )
}

fn ppc_high_float(value: &ApFloat) -> ApFloat {
    let (high, _) = ppc_words(value);
    ApFloat::from_bits_unchecked(ApFloatSemantics::IeeeDouble, &[high])
}

fn ppc_low_float(value: &ApFloat) -> ApFloat {
    let (_, low) = ppc_words(value);
    ApFloat::from_bits_unchecked(ApFloatSemantics::IeeeDouble, &[low])
}

fn ppc_from_high_low(high: &ApFloat, low: &ApFloat) -> Option<ApFloat> {
    Some(ApFloat::from_bits_unchecked(
        ApFloatSemantics::PpcDoubleDouble,
        &[
            low.to_bits().try_zext_u64()?,
            high.to_bits().try_zext_u64()?,
        ],
    ))
}

fn ppc_double_component(bits: u64) -> Option<Option<BinaryFloatComponents>> {
    let value = ApFloat::from_bits_unchecked(ApFloatSemantics::IeeeDouble, &[bits]);
    if value.is_zero() {
        return Some(None);
    }
    value.binary_components().map(Some)
}

fn ppc_double_double_components(value: &ApFloat) -> Option<BinaryFloatComponents> {
    let (high_bits, low_bits) = ppc_words(value);
    let high = ppc_double_component(high_bits)?;
    let low = ppc_double_component(low_bits)?;
    scaled_sum_components(&[high.as_ref(), low.as_ref()])?
}

fn scaled_sum_components(
    components: &[Option<&BinaryFloatComponents>],
) -> Option<Option<BinaryFloatComponents>> {
    let mut min_scale: Option<i32> = None;
    for component in components.iter().filter_map(|component| *component) {
        let scale = component_scale(component)?;
        min_scale = Some(min_scale.map_or(scale, |current| current.min(scale)));
    }
    let Some(min_scale) = min_scale else {
        return Some(None);
    };

    let mut work_width = 2;
    for component in components.iter().filter_map(|component| *component) {
        let scale = component_scale(component)?;
        let shift = u32::try_from(scale.checked_sub(min_scale)?).ok()?;
        work_width = work_width.max(
            component
                .magnitude
                .active_bits()
                .checked_add(shift)?
                .checked_add(2)?,
        );
    }

    let mut positive = ApInt::zero(work_width);
    let mut negative = ApInt::zero(work_width);
    for component in components.iter().filter_map(|component| *component) {
        let scale = component_scale(component)?;
        let shift = u32::try_from(scale.checked_sub(min_scale)?).ok()?;
        let term = shift_magnitude_to_width(&component.magnitude, shift, work_width)?;
        if component.negative {
            negative = negative.wrapping_add(&term);
        } else {
            positive = positive.wrapping_add(&term);
        }
    }

    let (is_negative, magnitude) = if positive.uge(&negative) {
        (false, positive.wrapping_sub(&negative))
    } else {
        (true, negative.wrapping_sub(&positive))
    };
    if magnitude.is_zero() {
        return Some(None);
    }
    let precision = magnitude.active_bits().max(1);
    let exponent = min_scale.checked_add(i32::try_from(precision.checked_sub(1)?).ok()?)?;
    Some(Some(BinaryFloatComponents {
        negative: is_negative,
        exponent,
        precision,
        magnitude,
    }))
}

fn ppc_is_denormal(value: &ApFloat) -> bool {
    if !matches!(value.category(), ApFloatCategory::Normal) {
        return false;
    }
    let high = ppc_high_float(value);
    let low = ppc_low_float(value);
    if high.is_denormal() || low.is_denormal() {
        return true;
    }
    let (sum, _) = high.add(&low, RoundingMode::NearestTiesToEven);
    !sum.bitwise_is_equal(&high)
}

fn ppc_in_lattice(high: &ApFloat, low: &ApFloat) -> bool {
    let (sum, _) = high.add(low, RoundingMode::NearestTiesToEven);
    sum.bitwise_is_equal(high)
}

fn ppc_harrison_ulp(value: &ApFloat) -> Option<ApFloat> {
    if value.is_nan() {
        return Some(ApFloat::qnan(
            ApFloatSemantics::IeeeDouble,
            ApFloatSign::Positive,
            NanPayload::Absent,
        ));
    }
    if value.is_infinity() {
        return Some(ApFloat::inf(
            ApFloatSemantics::IeeeDouble,
            sign_from_negative(value.is_negative()),
        ));
    }
    if value.is_zero()
        || value.is_denormal()
        || value.bitwise_is_equal(&ApFloat::smallest_normalized(
            ApFloatSemantics::IeeeDouble,
            sign_from_negative(value.is_negative()),
        ))
    {
        return Some(ApFloat::smallest(
            ApFloatSemantics::IeeeDouble,
            ApFloatSign::Positive,
        ));
    }
    let components = value.binary_components()?;
    let mut exponent = components.exponent;
    if components.magnitude.is_power_of_2() {
        exponent = exponent.checked_sub(1)?;
    }
    encode_binary_scaled(
        ApFloatSemantics::IeeeDouble,
        false,
        ApInt::from_words(1, &[1]),
        exponent.checked_sub(i32::try_from(ApFloatSemantics::IeeeDouble.precision() - 1).ok()?)?,
        RoundingMode::NearestTiesToEven,
    )
    .map(|(ulp, _)| ulp)
}

/// The `fcNaN` arm that `IEEEFloat::next` and `DoubleAPFloat::next` share.
///
/// IEEE-754R 2008 6.2 par 2: `nextUp(sNaN) = qNaN`, invalid flag set;
/// `nextUp(qNaN) = qNaN`, which must be the identity so the payload survives.
///
/// Upstream spells the signaling case `makeNaN(false, isNegative(), nullptr)` — a
/// **fresh, payload-less** quiet NaN carrying only the sign — not `makeQuiet()`.
/// The two differ: quieting `snan` leaves the "make it a NaN, not an infinity"
/// filler bit set alongside the quiet bit. This is a deliberate asymmetry with
/// `scalbn` / `frexp` / `convert`, which *do* quiet in place and keep the payload.
fn next_up_of_nan(value: &ApFloat) -> (ApFloat, ApFloatStatus) {
    if value.is_signaling() {
        return (
            ApFloat::qnan(
                value.semantics,
                sign_from_negative(value.is_negative()),
                NanPayload::Absent,
            ),
            ApFloatStatus::INVALID_OP,
        );
    }
    (value.clone(), ApFloatStatus::OK)
}

/// Ports nextUp, the body of `IEEEFloat::next`.
///
/// Upstream's arms for a `fltSemantics` with `NegativeZero` NaNs, no zero,
/// `NanOnly` or `FiniteOnly` non-finite behaviour, or no significand are not here:
/// [`ApFloatSemantics`] has none of those formats.
fn ieee_next_up(value: &ApFloat) -> (ApFloat, ApFloatStatus) {
    let semantics = value.semantics;
    let negative = value.is_negative();
    match value.category() {
        ApFloatCategory::Infinity => {
            // nextUp(+inf) = +inf
            if !negative {
                return (value.clone(), ApFloatStatus::OK);
            }
            // nextUp(-inf) = -getLargest()
            (
                ApFloat::largest(semantics, ApFloatSign::Negative),
                ApFloatStatus::OK,
            )
        }
        ApFloatCategory::Nan => next_up_of_nan(value),
        // nextUp(pm 0) = +getSmallest()
        ApFloatCategory::Zero => (
            ApFloat::smallest(semantics, ApFloatSign::Positive),
            ApFloatStatus::OK,
        ),
        ApFloatCategory::Normal => {
            // nextUp(-getSmallest()) = -0
            if value.is_smallest() && negative {
                return (
                    ApFloat::zero(semantics, ApFloatSign::Negative),
                    ApFloatStatus::OK,
                );
            }
            // nextUp(getLargest()) == INFINITY
            if value.is_largest() && !negative {
                return (
                    ApFloat::inf(semantics, ApFloatSign::Positive),
                    ApFloatStatus::OK,
                );
            }
            let Some(next) = ieee_next_up_of_normal(value) else {
                unreachable!(
                    "a finite non-zero value outside ppc_double_double has components, and \
                     stepping one that is neither boundary above stays in its format's range"
                );
            };
            (next, ApFloatStatus::OK)
        }
    }
}

/// `nextUp(normal) == normal + inc`, the tail of `IEEEFloat::next`'s `fcNormal`
/// arm. Here, as there, the significand carries its integer bit explicitly, and a
/// denormal has the minimum exponent with that bit clear.
fn ieee_next_up_of_normal(value: &ApFloat) -> Option<ApFloat> {
    let semantics = value.semantics;
    let BinaryFloatComponents {
        negative,
        mut exponent,
        precision,
        magnitude: mut significand,
    } = value.binary_components()?;
    let integer_bit = precision.checked_sub(1)?;
    let inc = ApInt::from_words(precision, &[1]);
    if negative {
        // We only cross a binade boundary if we are not in the smallest binade
        // and the significand, excluding the integer bit, is all zeros.
        let will_cross_binade_boundary =
            exponent != semantics.min_exponent() && !has_fraction_bits(&significand, integer_bit);
        // Decrement always: on a crossing it leaves a clear integer bit over all
        // ones, and on a normal -> denormal step the bit is meant to clear.
        significand = significand.wrapping_sub(&inc);
        if will_cross_binade_boundary {
            significand.set_bit(integer_bit);
            exponent = exponent.checked_sub(1)?;
        }
    } else {
        // A denormal always increments: it and the smallest normal binade have
        // the same exponent. `isSignificandAllOnes` excludes the integer bit.
        let fraction_mask = ApInt::low_bits_set(precision, integer_bit);
        let will_cross_binade_boundary =
            !value.is_denormal() && significand.bitand(&fraction_mask) == fraction_mask;
        if will_cross_binade_boundary {
            significand = ApInt::one_bit_set(precision, integer_bit);
            exponent = exponent.checked_add(1)?;
        } else {
            significand = significand.wrapping_add(&inc);
        }
    }
    finite_from_components(semantics, negative, exponent, &significand)
}

/// The `isFiniteNonZero` arm of `IEEEFloat::convertIEEEFloatToAPInt` and
/// `convertF80LongDoubleAPFloatToAPInt`, the pattern of upstream's
/// `(sign, exponent, significand)`: "denormals have exponent minExponent in
/// APFloat, but minExponent-1 in the actual IEEE representations".
fn finite_from_components(
    semantics: ApFloatSemantics,
    negative: bool,
    exponent: i32,
    significand: &ApInt,
) -> Option<ApFloat> {
    let integer_bit = semantics.precision().checked_sub(1)?;
    let mut biased_exponent = exponent.checked_add(exponent_bias(semantics)?)?;
    if biased_exponent == 1 && !significand.bit(integer_bit) {
        biased_exponent = 0;
    }
    let whole = significand.try_zext_u128()?;
    let bits = pack_decimal_bits(
        semantics,
        negative,
        u64::try_from(biased_exponent).ok()?,
        whole & low_bits_mask(integer_bit),
        whole,
    )?;
    Some(ApFloat::from_bits_unchecked(semantics, &bits))
}

fn ppc_next(value: &ApFloat, direction: ApFloatNextDirection) -> (ApFloat, ApFloatStatus) {
    if matches!(direction, ApFloatNextDirection::TowardNegative) {
        let negated = value.change_sign();
        let (next, status) = ppc_next(&negated, ApFloatNextDirection::TowardPositive);
        return (next.change_sign(), status);
    }
    if value.is_pos_infinity() {
        return (value.clone(), ApFloatStatus::OK);
    }
    if value.is_neg_infinity() {
        return (
            ApFloat::largest(ApFloatSemantics::PpcDoubleDouble, ApFloatSign::Negative),
            ApFloatStatus::OK,
        );
    }
    if value.is_nan() {
        return next_up_of_nan(value);
    }
    if value.is_zero() {
        return (
            ApFloat::smallest(ApFloatSemantics::PpcDoubleDouble, ApFloatSign::Positive),
            ApFloatStatus::OK,
        );
    }

    let high = ppc_high_float(value);
    let low = ppc_low_float(value);
    let (next_low, low_status) = low.next(ApFloatNextDirection::TowardPositive);
    if low_status.contains(ApFloatStatus::INVALID_OP) {
        return (value.clone(), low_status);
    }
    if ppc_in_lattice(&high, &next_low) {
        let Some(candidate) = ppc_from_high_low(&high, &next_low) else {
            return (value.clone(), ApFloatStatus::INVALID_OP);
        };
        if matches!(
            candidate.compare(&ApFloat::largest(
                ApFloatSemantics::PpcDoubleDouble,
                ApFloatSign::Positive,
            )),
            ApFloatCmpResult::GreaterThan
        ) {
            return (
                ApFloat::inf(ApFloatSemantics::PpcDoubleDouble, ApFloatSign::Positive),
                ApFloatStatus::OK,
            );
        }
        return (candidate, ApFloatStatus::OK);
    }

    let (next_high, _) = high.next(ApFloatNextDirection::TowardPositive);
    if next_high.is_infinity() {
        return (
            ApFloat::inf(ApFloatSemantics::PpcDoubleDouble, ApFloatSign::Positive),
            ApFloatStatus::OK,
        );
    }
    if next_high.is_zero() {
        return (
            ApFloat::zero(ApFloatSemantics::PpcDoubleDouble, ApFloatSign::Negative),
            ApFloatStatus::OK,
        );
    }
    let Some(ulp) = ppc_harrison_ulp(&next_high) else {
        return (value.clone(), ApFloatStatus::INVALID_OP);
    };
    let (half_ulp, _) = ulp.scalbn(-1, RoundingMode::TowardZero);
    let mut next_low = half_ulp.change_sign();
    if !ppc_in_lattice(&next_high, &next_low) {
        next_low = next_low.next(ApFloatNextDirection::TowardPositive).0;
    }
    let Some(candidate) = ppc_from_high_low(&next_high, &next_low) else {
        return (value.clone(), ApFloatStatus::INVALID_OP);
    };
    (candidate, ApFloatStatus::OK)
}

fn compare_ppc_double_double(lhs: &ApFloat, rhs: &ApFloat) -> Option<Ordering> {
    let lhs_bits = lhs.to_bits();
    let rhs_bits = rhs.to_bits();
    let lhs_words = lhs_bits.words();
    let rhs_words = rhs_bits.words();
    let lhs_high = ApFloat::from_bits_unchecked(
        ApFloatSemantics::IeeeDouble,
        &[lhs_words.get(1).copied().unwrap_or(0)],
    );
    let rhs_high = ApFloat::from_bits_unchecked(
        ApFloatSemantics::IeeeDouble,
        &[rhs_words.get(1).copied().unwrap_or(0)],
    );
    let high_ordering = cmp_result_to_ordering(lhs_high.compare(&rhs_high))?;
    if !matches!(high_ordering, Ordering::Equal) {
        return Some(high_ordering);
    }
    let lhs_low = ApFloat::from_bits_unchecked(
        ApFloatSemantics::IeeeDouble,
        &[lhs_words.first().copied().unwrap_or(0)],
    );
    let rhs_low = ApFloat::from_bits_unchecked(
        ApFloatSemantics::IeeeDouble,
        &[rhs_words.first().copied().unwrap_or(0)],
    );
    cmp_result_to_ordering(lhs_low.compare(&rhs_low))
}

fn cmp_result_to_ordering(result: ApFloatCmpResult) -> Option<Ordering> {
    match result {
        ApFloatCmpResult::LessThan => Some(Ordering::Less),
        ApFloatCmpResult::Equal => Some(Ordering::Equal),
        ApFloatCmpResult::GreaterThan => Some(Ordering::Greater),
        ApFloatCmpResult::Unordered => None,
    }
}

fn float_abs_cmp(lhs: &ApFloat, rhs: &ApFloat) -> Option<Ordering> {
    if lhs.is_zero() || rhs.is_zero() {
        return Some(match (lhs.is_zero(), rhs.is_zero()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => Ordering::Equal,
        });
    }
    if lhs.is_infinity() || rhs.is_infinity() {
        return Some(match (lhs.is_infinity(), rhs.is_infinity()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => Ordering::Equal,
        });
    }
    let lhs_components = lhs.binary_components()?;
    let rhs_components = rhs.binary_components()?;
    compare_binary_magnitude(&lhs_components, &rhs_components)
}

fn compare_binary_magnitude(
    lhs: &BinaryFloatComponents,
    rhs: &BinaryFloatComponents,
) -> Option<Ordering> {
    let lhs_scale = component_scale(lhs)?;
    let rhs_scale = component_scale(rhs)?;
    let common_scale = lhs_scale.min(rhs_scale);
    let lhs_shift = u32::try_from(lhs_scale.checked_sub(common_scale)?).ok()?;
    let rhs_shift = u32::try_from(rhs_scale.checked_sub(common_scale)?).ok()?;
    let lhs_width = lhs
        .magnitude
        .active_bits()
        .checked_add(lhs_shift)?
        .checked_add(1)?;
    let rhs_width = rhs
        .magnitude
        .active_bits()
        .checked_add(rhs_shift)?
        .checked_add(1)?;
    let work_width = lhs_width.max(rhs_width).max(1);
    let lhs_magnitude = lhs.magnitude.zext_or_trunc(work_width);
    let rhs_magnitude = rhs.magnitude.zext_or_trunc(work_width);
    let lhs_magnitude = if lhs_shift == 0 {
        lhs_magnitude
    } else {
        lhs_magnitude.checked_shl(lhs_shift)?
    };
    let rhs_magnitude = if rhs_shift == 0 {
        rhs_magnitude
    } else {
        rhs_magnitude.checked_shl(rhs_shift)?
    };
    if lhs_magnitude.ult(&rhs_magnitude) {
        Some(Ordering::Less)
    } else if lhs_magnitude.ugt(&rhs_magnitude) {
        Some(Ordering::Greater)
    } else {
        Some(Ordering::Equal)
    }
}

fn binary_component_is_integer(components: &BinaryFloatComponents) -> Option<bool> {
    let scale = component_scale(components)?;
    if scale >= 0 {
        Some(true)
    } else {
        Some(!any_low_bit_set(
            &components.magnitude,
            scale.unsigned_abs(),
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FiniteBinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Modulo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MagnitudeOp {
    Add,
    Subtract,
}

/// Index, within the stored bit pattern, of the bit that distinguishes a quiet
/// NaN from a signaling one.
///
/// Upstream spells this `semantics->precision - 2` as an offset into
/// `significandParts()` in `IEEEFloat::makeQuiet`. For every
/// semantics with an implicit leading significand bit, and for x87 where the
/// leading bit is stored explicitly, that offset is also the index into the
/// whole stored pattern, so `precision() - 2` is used directly.
///
/// `PpcDoubleDouble` is the exception, and deliberately so: upstream stores it
/// as a `DoubleAPFloat` pair and `APFloat::makeQuiet` reaches it through
/// `APFloat::makeQuiet`'s `getIEEE()`, which is the **high** `double`. So the bit
/// is the `IeeeDouble` quiet bit displaced into the high word, not an offset
/// derived from this semantics' own 106-bit precision — that number describes
/// the pair's combined significand and has no single quiet bit.
/// Force a `PpcDoubleDouble` value's residual half to **positive** zero.
///
/// Upstream's `DoubleAPFloat` factories sign only the leading component and
/// then set the residual with `Floats[1].makeZero(/*Neg=*/false)` —
/// `makeInf`, `makeZero`, `makeSmallest`, `makeSmallestNormalized`, and
/// `makeNaN` all do exactly that. Negating the whole 128-bit pattern instead,
/// as a plain `change_sign` does, leaves a `-0.0` residual that upstream never
/// produces, which is visible to `bitwise_is_equal` and to anything printing
/// the raw halves.
///
/// **`makeLargest` is the deliberate exception** and must not route through
/// here: it builds both halves and then calls `changeSign()`, so its residual
/// *is* negated. Every other semantics is returned untouched.
fn positive_ppc_residual(value: ApFloat) -> ApFloat {
    if !matches!(value.semantics, ApFloatSemantics::PpcDoubleDouble) {
        return value;
    }
    // llvmkit keeps the leading component in the high word (see
    // `ppc_words`), so the residual is word 0.
    let bits = value.to_bits();
    let leading = bits.words().get(1).copied().unwrap_or(0);
    ApFloat::from_bits_unchecked(ApFloatSemantics::PpcDoubleDouble, &[0, leading])
}

/// Where a NaN payload lives in the stored bit pattern: `(shift, width)`.
///
/// Upstream masks the payload to `precision - 1` bits of the significand
/// (`IEEEFloat::makeNaN`, "zero out the excess bits"). For every semantics
/// with a single significand that is the low `precision - 1` bits of the
/// pattern. `PpcDoubleDouble` again differs: its NaN lives entirely in one
/// `double` half, so the payload is that half's 52 significand bits, displaced
/// into the word llvmkit keeps the leading component in.
fn nan_payload_field(semantics: ApFloatSemantics) -> (u32, u32) {
    match semantics {
        ApFloatSemantics::PpcDoubleDouble => (64, ApFloatSemantics::IeeeDouble.precision() - 1),
        other => (0, other.precision() - 1),
    }
}

/// The significand precision `IEEEFloat::convert` shifts a NaN payload by.
///
/// `PpcDoubleDouble` again answers for its leading `double`, since that half
/// is where its NaN lives.
fn nan_significand_precision(semantics: ApFloatSemantics) -> u32 {
    match semantics {
        ApFloatSemantics::PpcDoubleDouble => ApFloatSemantics::IeeeDouble.precision(),
        other => other.precision(),
    }
}

fn quiet_bit_index(semantics: ApFloatSemantics) -> u32 {
    match semantics {
        ApFloatSemantics::PpcDoubleDouble => 64 + (ApFloatSemantics::IeeeDouble.precision() - 2),
        other => other.precision() - 2,
    }
}

fn special_binary_result(
    lhs: &ApFloat,
    rhs: &ApFloat,
    rounding: RoundingMode,
    op: FiniteBinaryOp,
) -> Option<(ApFloat, ApFloatStatus)> {
    match op {
        FiniteBinaryOp::Add => special_add_or_subtract(lhs, rhs, rounding, MagnitudeOp::Add),
        FiniteBinaryOp::Subtract => {
            special_add_or_subtract(lhs, rhs, rounding, MagnitudeOp::Subtract)
        }
        FiniteBinaryOp::Multiply => special_multiply(lhs, rhs),
        FiniteBinaryOp::Divide => special_divide(lhs, rhs),
        FiniteBinaryOp::Remainder | FiniteBinaryOp::Modulo => special_modulo(lhs, rhs),
    }
}

fn special_add_or_subtract(
    lhs: &ApFloat,
    rhs: &ApFloat,
    rounding: RoundingMode,
    op: MagnitudeOp,
) -> Option<(ApFloat, ApFloatStatus)> {
    if lhs.is_nan() || rhs.is_nan() {
        return Some(nan_binary_result(lhs, rhs));
    }
    let subtract = matches!(op, MagnitudeOp::Subtract);
    let rhs_negative = rhs.is_negative() != subtract;
    if lhs.is_infinity() || rhs.is_infinity() {
        if lhs.is_infinity() && rhs.is_infinity() {
            if lhs.is_negative() != rhs_negative {
                return Some(invalid_nan(lhs.semantics()));
            }
            return Some((lhs.clone(), ApFloatStatus::OK));
        }
        if lhs.is_infinity() {
            return Some((lhs.clone(), ApFloatStatus::OK));
        }
        return Some((
            ApFloat::inf(lhs.semantics(), sign_from_negative(rhs_negative)),
            ApFloatStatus::OK,
        ));
    }
    if lhs.is_zero() || rhs.is_zero() {
        if lhs.is_zero() && rhs.is_zero() {
            let negative = if lhs.is_negative() == rhs_negative {
                lhs.is_negative()
            } else {
                matches!(rounding, RoundingMode::TowardNegative)
            };
            return Some((
                ApFloat::zero(lhs.semantics(), sign_from_negative(negative)),
                ApFloatStatus::OK,
            ));
        }
        if lhs.is_zero() {
            return Some((with_sign(rhs, rhs_negative), ApFloatStatus::OK));
        }
        return Some((lhs.clone(), ApFloatStatus::OK));
    }
    None
}

fn special_multiply(lhs: &ApFloat, rhs: &ApFloat) -> Option<(ApFloat, ApFloatStatus)> {
    if lhs.is_nan() || rhs.is_nan() {
        return Some(nan_binary_result(lhs, rhs));
    }
    let negative = lhs.is_negative() != rhs.is_negative();
    if (lhs.is_zero() && rhs.is_infinity()) || (lhs.is_infinity() && rhs.is_zero()) {
        return Some(invalid_nan(lhs.semantics()));
    }
    if lhs.is_infinity() || rhs.is_infinity() {
        return Some((
            ApFloat::inf(lhs.semantics(), sign_from_negative(negative)),
            ApFloatStatus::OK,
        ));
    }
    if lhs.is_zero() || rhs.is_zero() {
        return Some((
            ApFloat::zero(lhs.semantics(), sign_from_negative(negative)),
            ApFloatStatus::OK,
        ));
    }
    None
}

fn special_fma_result(
    lhs: &ApFloat,
    multiplicand: &ApFloat,
    addend: &ApFloat,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let product_negative = lhs.is_negative() != multiplicand.is_negative();
    if (lhs.is_zero() && multiplicand.is_infinity())
        || (lhs.is_infinity() && multiplicand.is_zero())
    {
        return Some(invalid_nan(lhs.semantics()));
    }
    if lhs.is_nan() || multiplicand.is_nan() || addend.is_nan() {
        let mut status = ApFloatStatus::OK;
        if lhs.is_signaling() || multiplicand.is_signaling() || addend.is_signaling() {
            status.insert(ApFloatStatus::INVALID_OP);
        }
        if lhs.is_nan() {
            return Some((lhs.make_quiet(), status));
        }
        if multiplicand.is_nan() {
            return Some((multiplicand.make_quiet(), status));
        }
        return Some((addend.make_quiet(), status));
    }
    if lhs.is_infinity() || multiplicand.is_infinity() {
        if addend.is_infinity() && addend.is_negative() != product_negative {
            return Some(invalid_nan(lhs.semantics()));
        }
        return Some((
            ApFloat::inf(lhs.semantics(), sign_from_negative(product_negative)),
            ApFloatStatus::OK,
        ));
    }
    if addend.is_infinity() {
        return Some((addend.clone(), ApFloatStatus::OK));
    }
    if lhs.is_zero() || multiplicand.is_zero() {
        if addend.is_zero() {
            let negative = if product_negative == addend.is_negative() {
                product_negative
            } else {
                matches!(rounding, RoundingMode::TowardNegative)
            };
            return Some((
                ApFloat::zero(lhs.semantics(), sign_from_negative(negative)),
                ApFloatStatus::OK,
            ));
        }
        return Some((addend.clone(), ApFloatStatus::OK));
    }
    if addend.is_zero() {
        let lhs_components = lhs.binary_components()?;
        let rhs_components = multiplicand.binary_components()?;
        return finite_multiply(lhs.semantics(), &lhs_components, &rhs_components, rounding);
    }
    None
}

fn special_divide(lhs: &ApFloat, rhs: &ApFloat) -> Option<(ApFloat, ApFloatStatus)> {
    if lhs.is_nan() || rhs.is_nan() {
        return Some(nan_binary_result(lhs, rhs));
    }
    let negative = lhs.is_negative() != rhs.is_negative();
    if (lhs.is_zero() && rhs.is_zero()) || (lhs.is_infinity() && rhs.is_infinity()) {
        return Some(invalid_nan(lhs.semantics()));
    }
    if lhs.is_infinity() {
        return Some((
            ApFloat::inf(lhs.semantics(), sign_from_negative(negative)),
            ApFloatStatus::OK,
        ));
    }
    if rhs.is_zero() {
        let status = ApFloatStatus::DIV_BY_ZERO;
        return Some((
            ApFloat::inf(lhs.semantics(), sign_from_negative(negative)),
            status,
        ));
    }
    if rhs.is_infinity() {
        return Some((
            ApFloat::zero(lhs.semantics(), sign_from_negative(negative)),
            ApFloatStatus::OK,
        ));
    }
    if lhs.is_zero() {
        return Some((
            ApFloat::zero(lhs.semantics(), sign_from_negative(negative)),
            ApFloatStatus::OK,
        ));
    }
    None
}

fn special_modulo(lhs: &ApFloat, rhs: &ApFloat) -> Option<(ApFloat, ApFloatStatus)> {
    if lhs.is_nan() || rhs.is_nan() {
        return Some(nan_binary_result(lhs, rhs));
    }
    if lhs.is_zero() && !rhs.is_zero() {
        return Some((lhs.clone(), ApFloatStatus::OK));
    }
    if rhs.is_infinity() && lhs.is_finite() {
        return Some((lhs.clone(), ApFloatStatus::OK));
    }
    if rhs.is_zero() || lhs.is_infinity() {
        return Some(invalid_nan(lhs.semantics()));
    }
    None
}

fn nan_binary_result(lhs: &ApFloat, rhs: &ApFloat) -> (ApFloat, ApFloatStatus) {
    let mut status = ApFloatStatus::OK;
    if lhs.is_signaling() || rhs.is_signaling() {
        status.insert(ApFloatStatus::INVALID_OP);
    }
    let value = if lhs.is_nan() {
        lhs.make_quiet()
    } else {
        rhs.make_quiet()
    };
    (value, status)
}

fn invalid_nan(semantics: ApFloatSemantics) -> (ApFloat, ApFloatStatus) {
    (
        ApFloat::qnan(semantics, ApFloatSign::Positive, NanPayload::Absent),
        ApFloatStatus::INVALID_OP,
    )
}

fn with_sign(value: &ApFloat, negative: bool) -> ApFloat {
    if value.is_negative() == negative {
        value.clone()
    } else {
        value.change_sign()
    }
}

fn sign_from_negative(negative: bool) -> ApFloatSign {
    if negative {
        ApFloatSign::Negative
    } else {
        ApFloatSign::Positive
    }
}

fn convert_ppc_double_double(
    value: &ApFloat,
    to_semantics: ApFloatSemantics,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    if to_semantics == ApFloatSemantics::PpcDoubleDouble {
        return Some((value.clone(), ApFloatStatus::OK));
    }
    let components = ppc_double_double_components(value)?;
    let scale = component_scale(&components)?;
    encode_binary_scaled(
        to_semantics,
        components.negative,
        components.magnitude,
        scale,
        rounding,
    )
}

fn finite_add_or_subtract(
    semantics: ApFloatSemantics,
    lhs: &BinaryFloatComponents,
    rhs: &BinaryFloatComponents,
    rounding: RoundingMode,
    op: MagnitudeOp,
) -> Option<(ApFloat, ApFloatStatus)> {
    let lhs_scale = component_scale(lhs)?;
    let rhs_scale = component_scale(rhs)?;
    let common_scale = lhs_scale.min(rhs_scale);
    let lhs_shift = u32::try_from(lhs_scale.checked_sub(common_scale)?).ok()?;
    let rhs_shift = u32::try_from(rhs_scale.checked_sub(common_scale)?).ok()?;
    let lhs_width = lhs
        .magnitude
        .active_bits()
        .checked_add(lhs_shift)?
        .checked_add(2)?;
    let rhs_width = rhs
        .magnitude
        .active_bits()
        .checked_add(rhs_shift)?
        .checked_add(2)?;
    let work_width = lhs_width.max(rhs_width).max(2);
    let lhs_value = shift_magnitude_to_width(&lhs.magnitude, lhs_shift, work_width)?;
    let rhs_value = shift_magnitude_to_width(&rhs.magnitude, rhs_shift, work_width)?;
    let rhs_negative = rhs.negative != matches!(op, MagnitudeOp::Subtract);
    if lhs.negative == rhs_negative {
        return encode_binary_scaled(
            semantics,
            lhs.negative,
            lhs_value.wrapping_add(&rhs_value),
            common_scale,
            rounding,
        );
    }
    let (negative, magnitude) = if lhs_value.uge(&rhs_value) {
        (lhs.negative, lhs_value.wrapping_sub(&rhs_value))
    } else {
        (rhs_negative, rhs_value.wrapping_sub(&lhs_value))
    };
    if magnitude.is_zero() {
        return Some((
            ApFloat::zero(
                semantics,
                sign_from_negative(matches!(rounding, RoundingMode::TowardNegative)),
            ),
            ApFloatStatus::OK,
        ));
    }
    encode_binary_scaled(semantics, negative, magnitude, common_scale, rounding)
}
fn finite_fused_multiply_add(
    semantics: ApFloatSemantics,
    lhs: &BinaryFloatComponents,
    rhs: &BinaryFloatComponents,
    addend: &BinaryFloatComponents,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let lhs_scale = component_scale(lhs)?;
    let rhs_scale = component_scale(rhs)?;
    let product_scale = lhs_scale.checked_add(rhs_scale)?;
    let add_scale = component_scale(addend)?;
    let common_scale = product_scale.min(add_scale);
    let product_shift = u32::try_from(product_scale.checked_sub(common_scale)?).ok()?;
    let add_shift = u32::try_from(add_scale.checked_sub(common_scale)?).ok()?;
    let product_width = lhs
        .magnitude
        .active_bits()
        .checked_add(rhs.magnitude.active_bits())?
        .checked_add(product_shift)?
        .checked_add(2)?;
    let add_width = addend
        .magnitude
        .active_bits()
        .checked_add(add_shift)?
        .checked_add(2)?;
    let work_width = product_width.max(add_width).max(2);
    let lhs_value = lhs.magnitude.zext_or_trunc(work_width);
    let rhs_value = rhs.magnitude.zext_or_trunc(work_width);
    let product = lhs_value.wrapping_mul(&rhs_value);
    let product = shift_magnitude_to_width(&product, product_shift, work_width)?;
    let add_value = shift_magnitude_to_width(&addend.magnitude, add_shift, work_width)?;
    let product_negative = lhs.negative != rhs.negative;
    if product_negative == addend.negative {
        return encode_binary_scaled(
            semantics,
            product_negative,
            product.wrapping_add(&add_value),
            common_scale,
            rounding,
        );
    }
    let (negative, magnitude) = if product.uge(&add_value) {
        (product_negative, product.wrapping_sub(&add_value))
    } else {
        (addend.negative, add_value.wrapping_sub(&product))
    };
    if magnitude.is_zero() {
        return Some((
            ApFloat::zero(
                semantics,
                sign_from_negative(matches!(rounding, RoundingMode::TowardNegative)),
            ),
            ApFloatStatus::OK,
        ));
    }
    encode_binary_scaled(semantics, negative, magnitude, common_scale, rounding)
}

fn finite_multiply(
    semantics: ApFloatSemantics,
    lhs: &BinaryFloatComponents,
    rhs: &BinaryFloatComponents,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let lhs_scale = component_scale(lhs)?;
    let rhs_scale = component_scale(rhs)?;
    let scale = lhs_scale.checked_add(rhs_scale)?;
    let work_width = lhs
        .magnitude
        .active_bits()
        .checked_add(rhs.magnitude.active_bits())?
        .checked_add(2)?
        .max(2);
    let lhs_value = lhs.magnitude.zext_or_trunc(work_width);
    let rhs_value = rhs.magnitude.zext_or_trunc(work_width);
    encode_binary_scaled(
        semantics,
        lhs.negative != rhs.negative,
        lhs_value.wrapping_mul(&rhs_value),
        scale,
        rounding,
    )
}

fn finite_divide(
    semantics: ApFloatSemantics,
    lhs: &BinaryFloatComponents,
    rhs: &BinaryFloatComponents,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let scale = component_scale(lhs)?.checked_sub(component_scale(rhs)?)?;
    encode_binary_rational_scaled(
        semantics,
        lhs.negative != rhs.negative,
        lhs.magnitude.clone(),
        rhs.magnitude.clone(),
        scale,
        rounding,
    )
}

fn finite_modulo(
    semantics: ApFloatSemantics,
    lhs: &BinaryFloatComponents,
    rhs: &BinaryFloatComponents,
) -> Option<(ApFloat, ApFloatStatus)> {
    let lhs_scale = component_scale(lhs)?;
    let rhs_scale = component_scale(rhs)?;
    let common_scale = lhs_scale.min(rhs_scale);
    let lhs_shift = u32::try_from(lhs_scale.checked_sub(common_scale)?).ok()?;
    let rhs_shift = u32::try_from(rhs_scale.checked_sub(common_scale)?).ok()?;
    let lhs_width = lhs
        .magnitude
        .active_bits()
        .checked_add(lhs_shift)?
        .checked_add(1)?;
    let rhs_width = rhs
        .magnitude
        .active_bits()
        .checked_add(rhs_shift)?
        .checked_add(1)?;
    let work_width = lhs_width.max(rhs_width).max(2);
    let lhs_value = shift_magnitude_to_width(&lhs.magnitude, lhs_shift, work_width)?;
    let rhs_value = shift_magnitude_to_width(&rhs.magnitude, rhs_shift, work_width)?;
    let remainder = lhs_value.checked_urem(&rhs_value)?;
    if remainder.is_zero() {
        return Some((
            ApFloat::zero(semantics, sign_from_negative(lhs.negative)),
            ApFloatStatus::OK,
        ));
    }
    encode_binary_scaled(
        semantics,
        lhs.negative,
        remainder,
        common_scale,
        RoundingMode::NearestTiesToEven,
    )
}

fn finite_remainder(
    semantics: ApFloatSemantics,
    lhs: &BinaryFloatComponents,
    rhs: &BinaryFloatComponents,
) -> Option<(ApFloat, ApFloatStatus)> {
    let lhs_scale = component_scale(lhs)?;
    let rhs_scale = component_scale(rhs)?;
    let common_scale = lhs_scale.min(rhs_scale);
    let lhs_shift = u32::try_from(lhs_scale.checked_sub(common_scale)?).ok()?;
    let rhs_shift = u32::try_from(rhs_scale.checked_sub(common_scale)?).ok()?;
    let lhs_width = lhs
        .magnitude
        .active_bits()
        .checked_add(lhs_shift)?
        .checked_add(1)?;
    let rhs_width = rhs
        .magnitude
        .active_bits()
        .checked_add(rhs_shift)?
        .checked_add(1)?;
    let work_width = lhs_width.max(rhs_width).max(2);
    let lhs_value = shift_magnitude_to_width(&lhs.magnitude, lhs_shift, work_width)?;
    let rhs_value = shift_magnitude_to_width(&rhs.magnitude, rhs_shift, work_width)?;
    let divrem = lhs_value.udivrem(&rhs_value)?;
    let remainder = divrem.remainder().clone();
    if remainder.is_zero() {
        return Some((
            ApFloat::zero(semantics, sign_from_negative(lhs.negative)),
            ApFloatStatus::OK,
        ));
    }
    let cmp_width = work_width.checked_add(1)?;
    let twice_remainder = remainder.zext_or_trunc(cmp_width).checked_shl(1)?;
    let rhs_value = rhs_value.zext_or_trunc(cmp_width);
    let round_away_from_remainder = twice_remainder.ugt(&rhs_value)
        || (twice_remainder.eq_ap_int(&rhs_value) && divrem.quotient().bit(0));
    if round_away_from_remainder {
        return encode_binary_scaled(
            semantics,
            !lhs.negative,
            rhs_value.wrapping_sub(&remainder.zext_or_trunc(cmp_width)),
            common_scale,
            RoundingMode::NearestTiesToEven,
        );
    }
    encode_binary_scaled(
        semantics,
        lhs.negative,
        remainder,
        common_scale,
        RoundingMode::NearestTiesToEven,
    )
}

fn component_scale(components: &BinaryFloatComponents) -> Option<i32> {
    components
        .exponent
        .checked_sub(i32::try_from(components.precision.checked_sub(1)?).ok()?)
}

fn shift_magnitude_to_width(magnitude: &ApInt, shift: u32, width: u32) -> Option<ApInt> {
    let extended = magnitude.zext_or_trunc(width);
    if shift == 0 {
        Some(extended)
    } else {
        extended.checked_shl(shift)
    }
}

fn encode_binary_scaled(
    semantics: ApFloatSemantics,
    negative: bool,
    magnitude: ApInt,
    scale: i32,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    encode_binary_rational_scaled(
        semantics,
        negative,
        magnitude,
        ApInt::from_words(1, &[1]),
        scale,
        rounding,
    )
}

// Mirrors `DoubleAPFloat::convertFromUnsignedParts` and
// `IEEEFloat::convertPPCDoubleDoubleLegacyAPFloatToAPInt`: form the nearest
// high double first, then encode the exact residual as the low double.
fn encode_ppc_double_double_rational(
    negative: bool,
    numerator: ApInt,
    denominator: ApInt,
    scale: i32,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    if denominator.is_zero() {
        return None;
    }
    let (high, _) = encode_binary_rational_scaled(
        ApFloatSemantics::IeeeDouble,
        negative,
        numerator.clone(),
        denominator.clone(),
        scale,
        RoundingMode::NearestTiesToEven,
    )?;
    if high.is_infinity() {
        return Some(overflow_result(
            ApFloatSemantics::PpcDoubleDouble,
            negative,
            rounding,
        ));
    }
    if high.is_zero() {
        let (low, status) = encode_binary_rational_scaled(
            ApFloatSemantics::IeeeDouble,
            negative,
            numerator,
            denominator,
            scale,
            rounding,
        )?;
        if low.is_zero() {
            return Some((
                ApFloat::zero(
                    ApFloatSemantics::PpcDoubleDouble,
                    sign_from_negative(negative),
                ),
                status,
            ));
        }
        let zero = ApFloat::zero(ApFloatSemantics::IeeeDouble, ApFloatSign::Positive);
        return Some((ppc_from_high_low(&low, &zero)?, status));
    }

    let high_component = high.binary_components()?;
    let (residual_negative, residual, denominator, residual_scale) =
        residual_rational_after_component(
            negative,
            numerator,
            denominator,
            scale,
            &high_component,
        )?;
    let (low, status) = if residual.is_zero() {
        (
            ApFloat::zero(ApFloatSemantics::IeeeDouble, ApFloatSign::Positive),
            ApFloatStatus::OK,
        )
    } else {
        encode_binary_rational_scaled(
            ApFloatSemantics::IeeeDouble,
            residual_negative,
            residual,
            denominator,
            residual_scale,
            rounding,
        )?
    };
    let value = ppc_from_high_low(&high, &low)?;
    let limit = ApFloat::largest(
        ApFloatSemantics::PpcDoubleDouble,
        sign_from_negative(negative),
    );
    let overflow = if negative {
        matches!(value.compare(&limit), ApFloatCmpResult::LessThan)
    } else {
        matches!(value.compare(&limit), ApFloatCmpResult::GreaterThan)
    };
    if overflow {
        return Some(overflow_result(
            ApFloatSemantics::PpcDoubleDouble,
            negative,
            rounding,
        ));
    }
    Some((value, status))
}

fn residual_rational_after_component(
    value_negative: bool,
    numerator: ApInt,
    denominator: ApInt,
    scale: i32,
    component: &BinaryFloatComponents,
) -> Option<(bool, ApInt, ApInt, i32)> {
    if denominator.is_zero() {
        return None;
    }
    let component_scale = component_scale(component)?;
    let common_scale = scale.min(component_scale);
    let value_shift = u32::try_from(scale.checked_sub(common_scale)?).ok()?;
    let component_shift = u32::try_from(component_scale.checked_sub(common_scale)?).ok()?;
    let value_width = numerator
        .active_bits()
        .checked_add(value_shift)?
        .checked_add(2)?;
    let component_width = component
        .magnitude
        .active_bits()
        .checked_add(denominator.active_bits())?
        .checked_add(component_shift)?
        .checked_add(2)?;
    let work_width = value_width.max(component_width).max(2);
    let value_term = shift_magnitude_to_width(&numerator, value_shift, work_width)?;
    let component_product = component
        .magnitude
        .zext_or_trunc(work_width)
        .wrapping_mul(&denominator.zext_or_trunc(work_width));
    let component_term = if component_shift == 0 {
        component_product
    } else {
        component_product.checked_shl(component_shift)?
    };

    let mut positive = ApInt::zero(work_width);
    let mut negative = ApInt::zero(work_width);
    if value_negative {
        negative = negative.wrapping_add(&value_term);
    } else {
        positive = positive.wrapping_add(&value_term);
    }
    if component.negative {
        positive = positive.wrapping_add(&component_term);
    } else {
        negative = negative.wrapping_add(&component_term);
    }

    let (residual_negative, residual) = if positive.uge(&negative) {
        (false, positive.wrapping_sub(&negative))
    } else {
        (true, negative.wrapping_sub(&positive))
    };
    Some((residual_negative, residual, denominator, common_scale))
}

fn encode_binary_rational_scaled(
    semantics: ApFloatSemantics,
    negative: bool,
    numerator: ApInt,
    denominator: ApInt,
    scale: i32,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    if numerator.is_zero() {
        return Some((
            ApFloat::zero(semantics, sign_from_negative(negative)),
            ApFloatStatus::OK,
        ));
    }
    if matches!(semantics, ApFloatSemantics::PpcDoubleDouble) {
        return encode_ppc_double_double_rational(
            negative,
            numerator,
            denominator,
            scale,
            rounding,
        );
    }
    let bias = exponent_bias(semantics)?;
    let precision = semantics.precision();
    let mut exponent =
        rational_binary_exponent_wide(&numerator, &denominator)?.checked_add(scale)?;
    let max_exponent = max_exponent_field(semantics)?;
    let exponent_field = exponent.checked_add(bias)?;
    if exponent_field <= 0 {
        return encode_binary_rational_subnormal(
            semantics,
            negative,
            numerator,
            denominator,
            scale,
            rounding,
        );
    }
    if exponent_field >= max_exponent {
        return Some(overflow_result(semantics, negative, rounding));
    }
    let shift = scale
        .checked_add(i32::try_from(precision.checked_sub(1)?).ok()?)?
        .checked_sub(exponent)?;
    let (scaled_numerator, scaled_denominator) =
        scale_rational_by_power_of_two(numerator, denominator, shift)?;
    let (mut significand, inexact) =
        round_apint_div_wide(scaled_numerator, scaled_denominator, rounding, negative)?;
    if apint_ge_power_of_two(&significand, precision)? {
        significand = significand.checked_lshr(1)?;
        exponent = exponent.checked_add(1)?;
    }
    let exponent_field = exponent.checked_add(bias)?;
    if exponent_field >= max_exponent {
        return Some(overflow_result(semantics, negative, rounding));
    }
    let fraction_width = significand.bit_width().max(precision);
    let significand = significand.zext_or_trunc(fraction_width);
    let hidden = ApInt::one_bit_set(fraction_width, precision.checked_sub(1)?);
    let fraction = significand.wrapping_sub(&hidden).try_zext_u128()?;
    let bits = pack_decimal_bits(
        semantics,
        negative,
        u64::try_from(exponent_field).ok()?,
        fraction,
        significand.try_zext_u128()?,
    )?;
    Some((
        ApFloat::from_bits_unchecked(semantics, &bits),
        status_from_inexact(inexact),
    ))
}

fn encode_binary_rational_subnormal(
    semantics: ApFloatSemantics,
    negative: bool,
    numerator: ApInt,
    denominator: ApInt,
    scale: i32,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let bias = exponent_bias(semantics)?;
    let fraction_bits = semantics.precision().checked_sub(1)?;
    let unit_exponent = 1i32
        .checked_sub(bias)?
        .checked_sub(i32::try_from(fraction_bits).ok()?)?;
    let shift = scale.checked_sub(unit_exponent)?;
    let (scaled_numerator, scaled_denominator) =
        scale_rational_by_power_of_two(numerator, denominator, shift)?;
    let (significand, inexact) =
        round_apint_div_wide(scaled_numerator, scaled_denominator, rounding, negative)?;
    let mut status = status_from_inexact(inexact);
    if inexact {
        status.insert(ApFloatStatus::UNDERFLOW);
    }
    if significand.is_zero() {
        return Some((
            ApFloat::zero(semantics, sign_from_negative(negative)),
            status,
        ));
    }
    let (exponent, fraction, significand_bits) =
        if apint_ge_power_of_two(&significand, fraction_bits)? {
            let width = significand.bit_width().max(fraction_bits.checked_add(1)?);
            let hidden = ApInt::one_bit_set(width, fraction_bits);
            (1_u64, 0_u128, hidden.try_zext_u128()?)
        } else {
            let fraction = significand.try_zext_u128()?;
            (0_u64, fraction, fraction)
        };
    let bits = pack_decimal_bits(semantics, negative, exponent, fraction, significand_bits)?;
    Some((ApFloat::from_bits_unchecked(semantics, &bits), status))
}

fn scale_rational_by_power_of_two(
    numerator: ApInt,
    denominator: ApInt,
    shift: i32,
) -> Option<(ApInt, ApInt)> {
    if shift >= 0 {
        Some((
            apint_shl_ext(&numerator, u32::try_from(shift).ok()?)?,
            denominator,
        ))
    } else {
        Some((
            numerator,
            apint_shl_ext(&denominator, shift.unsigned_abs())?,
        ))
    }
}

fn apint_shl_ext(value: &ApInt, amount: u32) -> Option<ApInt> {
    let width = value
        .active_bits()
        .checked_add(amount)?
        .checked_add(1)?
        .max(1);
    let extended = value.zext_or_trunc(width);
    if amount == 0 {
        Some(extended)
    } else {
        extended.checked_shl(amount)
    }
}

fn rational_binary_exponent_wide(numerator: &ApInt, denominator: &ApInt) -> Option<i32> {
    let num_bits = i32::try_from(numerator.active_bits()).ok()?;
    let den_bits = i32::try_from(denominator.active_bits()).ok()?;
    let mut exponent = num_bits.checked_sub(den_bits)?;
    if !rational_ge_power_of_two_wide(numerator, denominator, exponent)? {
        exponent = exponent.checked_sub(1)?;
    }
    while rational_ge_power_of_two_wide(numerator, denominator, exponent.checked_add(1)?)? {
        exponent = exponent.checked_add(1)?;
    }
    Some(exponent)
}

fn rational_ge_power_of_two_wide(
    numerator: &ApInt,
    denominator: &ApInt,
    exponent: i32,
) -> Option<bool> {
    if exponent >= 0 {
        let shifted_denominator = apint_shl_ext(denominator, u32::try_from(exponent).ok()?)?;
        apint_uge_wide(numerator, &shifted_denominator)
    } else {
        let shifted_numerator = apint_shl_ext(numerator, exponent.unsigned_abs())?;
        apint_uge_wide(&shifted_numerator, denominator)
    }
}

fn apint_uge_wide(lhs: &ApInt, rhs: &ApInt) -> Option<bool> {
    let width = lhs
        .active_bits()
        .max(rhs.active_bits())
        .checked_add(1)?
        .max(1);
    Some(lhs.zext_or_trunc(width).uge(&rhs.zext_or_trunc(width)))
}

fn round_apint_div_wide(
    numerator: ApInt,
    denominator: ApInt,
    rounding: RoundingMode,
    negative: bool,
) -> Option<(ApInt, bool)> {
    if denominator.is_zero() {
        return None;
    }
    let width = numerator
        .active_bits()
        .max(denominator.active_bits())
        .checked_add(2)?
        .max(2);
    let numerator = numerator.zext_or_trunc(width);
    let denominator = denominator.zext_or_trunc(width);
    let divrem = numerator.udivrem(&denominator)?;
    let cmp_width = width.checked_add(1)?;
    let mut quotient = divrem.quotient().zext_or_trunc(cmp_width);
    let remainder = divrem.remainder();
    if remainder.is_zero() {
        return Some((quotient, false));
    }
    let twice_remainder = remainder.zext_or_trunc(cmp_width).checked_shl(1)?;
    let denominator = denominator.zext_or_trunc(cmp_width);
    let increment = match rounding {
        RoundingMode::NearestTiesToEven => {
            twice_remainder.ugt(&denominator)
                || (twice_remainder.eq_ap_int(&denominator) && quotient.bit(0))
        }
        RoundingMode::NearestTiesToAway => twice_remainder.uge(&denominator),
        RoundingMode::TowardZero => false,
        RoundingMode::TowardPositive => !negative,
        RoundingMode::TowardNegative => negative,
    };
    if increment {
        quotient = quotient.wrapping_add(&ApInt::from_words(cmp_width, &[1]));
    }
    Some((quotient, true))
}

fn apint_ge_power_of_two(value: &ApInt, bit: u32) -> Option<bool> {
    let width = value.bit_width().max(bit.checked_add(1)?);
    Some(
        value
            .zext_or_trunc(width)
            .uge(&ApInt::one_bit_set(width, bit)),
    )
}

fn max_exponent_field(semantics: ApFloatSemantics) -> Option<i32> {
    1i32.checked_shl(exponent_bits(semantics)?)?.checked_sub(1)
}

fn overflow_result(
    semantics: ApFloatSemantics,
    negative: bool,
    rounding: RoundingMode,
) -> (ApFloat, ApFloatStatus) {
    let rounds_to_infinity = match rounding {
        RoundingMode::NearestTiesToEven | RoundingMode::NearestTiesToAway => true,
        RoundingMode::TowardZero => false,
        RoundingMode::TowardPositive => !negative,
        RoundingMode::TowardNegative => negative,
    };
    let value = if rounds_to_infinity {
        ApFloat::inf(semantics, sign_from_negative(negative))
    } else {
        ApFloat::largest(semantics, sign_from_negative(negative))
    };
    let mut status = ApFloatStatus::OVERFLOW;
    status.insert(ApFloatStatus::INEXACT);
    (value, status)
}

fn status_from_inexact(inexact: bool) -> ApFloatStatus {
    let mut status = ApFloatStatus::OK;
    if inexact {
        status.insert(ApFloatStatus::INEXACT);
    }
    status
}

fn round_power_of_two_div(
    value: &ApInt,
    shift: u32,
    rounding: RoundingMode,
    negative: bool,
) -> (ApInt, Exactness) {
    let mut quotient = if shift == 0 {
        value.clone()
    } else {
        value
            .checked_lshr(shift)
            .unwrap_or_else(|| ApInt::zero(value.bit_width()))
    };
    if !any_low_bit_set(value, shift) {
        return (quotient, Exactness::Exact);
    }
    let half_cmp = low_bits_cmp_half(value, shift);
    let increment = match rounding {
        RoundingMode::NearestTiesToEven => {
            matches!(half_cmp, Ordering::Greater)
                || (matches!(half_cmp, Ordering::Equal) && quotient.bit(0))
        }
        RoundingMode::NearestTiesToAway => !matches!(half_cmp, Ordering::Less),
        RoundingMode::TowardZero => false,
        RoundingMode::TowardPositive => !negative,
        RoundingMode::TowardNegative => negative,
    };
    if increment {
        quotient = quotient.wrapping_add(&ApInt::from_words(quotient.bit_width(), &[1]));
    }
    (quotient, Exactness::Inexact)
}

fn integer_magnitude_out_of_range(
    magnitude: &ApInt,
    width: u32,
    signedness: Signedness,
    negative: bool,
) -> bool {
    if width == 0 {
        return true;
    }
    if magnitude.is_zero() {
        return false;
    }
    match signedness {
        Signedness::Unsigned => negative || magnitude.active_bits() > width,
        Signedness::Signed => {
            let Some(limit_bit) = width.checked_sub(1) else {
                return true;
            };
            let Some(compare_width) = magnitude.active_bits().max(width).checked_add(1) else {
                return true;
            };
            let magnitude = magnitude.zext_or_trunc(compare_width);
            let limit = ApInt::one_bit_set(compare_width, limit_bit);
            if negative {
                magnitude.ugt(&limit)
            } else {
                magnitude.uge(&limit)
            }
        }
    }
}

fn any_low_bit_set(value: &ApInt, count: u32) -> bool {
    let mut bit = 0u32;
    let limit = count.min(value.bit_width());
    while bit < limit {
        if value.bit(bit) {
            return true;
        }
        bit += 1;
    }
    false
}

fn low_bits_cmp_half(value: &ApInt, count: u32) -> Ordering {
    let Some(half_bit) = count.checked_sub(1) else {
        return Ordering::Equal;
    };
    if !value.bit(half_bit) {
        return Ordering::Less;
    }
    if any_low_bit_set(value, half_bit) {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

fn low_u128_from_apint(bits: &ApInt) -> u128 {
    let words = bits.words();
    let low = u128::from(words.first().copied().unwrap_or(0));
    let high = u128::from(words.get(1).copied().unwrap_or(0));
    low | (high << 64)
}

fn low_bits_mask(bits: u32) -> u128 {
    match bits {
        0 => 0,
        128.. => u128::MAX,
        bits => (1u128 << bits) - 1,
    }
}

fn apint_from_u128_with_width(width: u32, value: u128) -> ApInt {
    let low = u64::try_from(value & u128::from(u64::MAX)).unwrap_or(0);
    let high = u64::try_from(value >> 64).unwrap_or(0);
    ApInt::from_words(width, &[low, high])
}
struct DecimalParts {
    negative: bool,
    digits: String,
    exp10: i32,
}

/// `inf` / `nan` / `snan`, with an optional sign and an optional NaN payload.
/// Ports `IEEEFloat::convertFromStringSpecials`; `lower`
/// is already lowercased and trimmed.
fn string_specials(semantics: ApFloatSemantics, lower: &str) -> Option<ApFloat> {
    let (negative, rest) = match lower.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, lower.strip_prefix('+').unwrap_or(lower)),
    };
    let sign = sign_from_negative(negative);
    if rest == "inf" || rest == "infinity" {
        return Some(ApFloat::inf(semantics, sign));
    }
    // A leading `s` marks a signaling NaN. Upstream reads it case-insensitively
    // even though the rest of this function is case-sensitive.
    let (signaling, rest) = match rest.strip_prefix('s') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let payload_text = rest.strip_prefix("nan")?;
    if payload_text.is_empty() {
        return Some(ApFloat::nan(semantics, sign, NanPayload::Absent, signaling));
    }
    // Upstream allows the payload in parentheses, and takes its radix from the
    // usual C prefixes: `0x` is hex, a bare leading `0` is octal, else decimal.
    let payload_text = match payload_text.strip_prefix('(') {
        Some(inner) => inner.strip_suffix(')').filter(|s| !s.is_empty())?,
        None => payload_text,
    };
    let (radix, payload_digits) = match payload_text.strip_prefix("0x") {
        Some(hex) => (16, hex),
        None => match payload_text.strip_prefix('0') {
            Some(octal) if !octal.is_empty() => (8, octal),
            _ => (10, payload_text),
        },
    };
    let payload = ApInt::from_string(semantics.bit_width(), payload_digits, radix).ok()?;
    Some(ApFloat::nan(
        semantics,
        sign,
        NanPayload::Bits(&payload),
        signaling,
    ))
}

/// `0x` significand with a mandatory `p` binary exponent. Ports
/// `IEEEFloat::convertFromHexadecimalString`; `hex` is
/// everything after the `0x`, already lowercased and sign-stripped.
///
/// Upstream accumulates nibbles straight into the significand and tracks a
/// lost fraction as it overflows. llvmkit instead builds the exact integer the
/// digits spell and hands it to the same rational encoder the decimal path
/// uses, as `value = significand × 2^(exponent − 4 × fractional_digits)`.
/// Rounding then happens in one place for both grammars.
fn hex_to_semantic_float(
    semantics: ApFloatSemantics,
    negative: bool,
    hex: &str,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let (significand_text, exponent_text) = hex.split_once('p')?;
    let exponent: i32 = match exponent_text.strip_prefix('+') {
        Some(rest) => rest.parse().ok()?,
        None => exponent_text.parse().ok()?,
    };

    let mut digits = String::new();
    let mut fractional_digits: i32 = 0;
    let mut past_point = false;
    for ch in significand_text.chars() {
        if ch == '.' {
            if past_point {
                return None;
            }
            past_point = true;
            continue;
        }
        ch.to_digit(16)?;
        digits.push(ch);
        if past_point {
            fractional_digits = fractional_digits.checked_add(1)?;
        }
    }
    if digits.is_empty() {
        return None;
    }

    // Four bits per nibble, plus headroom so the value is exact before rounding.
    let width = u32::try_from(digits.len())
        .ok()?
        .checked_mul(4)?
        .checked_add(8)?;
    let numerator = ApInt::from_string(width, &digits, 16).ok()?;
    let denominator = ApInt::from_words(width, &[1]);
    let scale = exponent.checked_sub(fractional_digits.checked_mul(4)?)?;
    encode_binary_rational_scaled(semantics, negative, numerator, denominator, scale, rounding)
}

fn decimal_to_semantic_float(
    semantics: ApFloatSemantics,
    text: &str,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let parts = parse_decimal_parts(text)?;
    if decimal_digits_are_zero(&parts.digits) {
        return Some((
            ApFloat::zero(
                semantics,
                if parts.negative {
                    ApFloatSign::Negative
                } else {
                    ApFloatSign::Positive
                },
            ),
            ApFloatStatus::OK,
        ));
    }
    if matches!(semantics, ApFloatSemantics::PpcDoubleDouble) {
        return decimal_to_ppc_double_double(&parts, rounding);
    }
    let (numerator, denominator) = decimal_rational(&parts, semantics.precision())?;
    encode_decimal_rational(semantics, parts.negative, numerator, denominator, rounding)
}

fn decimal_to_ppc_double_double(
    parts: &DecimalParts,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let (numerator, denominator) =
        decimal_rational(parts, ApFloatSemantics::PpcDoubleDouble.precision())?;
    encode_binary_rational_scaled(
        ApFloatSemantics::PpcDoubleDouble,
        parts.negative,
        numerator,
        denominator,
        0,
        rounding,
    )
}

fn parse_decimal_parts(text: &str) -> Option<DecimalParts> {
    if text.contains("0x") || text.contains("0xk") || text.contains("0xl") || text.contains("0xr") {
        return None;
    }
    let (mantissa, exp_text) = text.split_once('e').unwrap_or((text, "0"));
    let exp_from_suffix = exp_text.parse::<i32>().ok()?;
    let (negative, mantissa) = if let Some(rest) = mantissa.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = mantissa.strip_prefix('+') {
        (false, rest)
    } else {
        (false, mantissa)
    };
    let mut digits = String::new();
    let mut saw_digit = false;
    let mut fractional_digits = 0i32;
    let mut past_point = false;
    for ch in mantissa.chars() {
        if ch == '.' {
            if past_point {
                return None;
            }
            past_point = true;
            continue;
        }
        ch.to_digit(10)?;
        saw_digit = true;
        digits.push(ch);
        if past_point {
            fractional_digits = fractional_digits.checked_add(1)?;
        }
    }
    if !saw_digit {
        return None;
    }
    Some(DecimalParts {
        negative,
        digits,
        exp10: exp_from_suffix.checked_sub(fractional_digits)?,
    })
}

fn decimal_digits_are_zero(digits: &str) -> bool {
    digits.bytes().all(|b| b == b'0')
}

fn decimal_rational(parts: &DecimalParts, precision: u32) -> Option<(ApInt, ApInt)> {
    let significant = parts.digits.trim_start_matches('0');
    let significant = if significant.is_empty() {
        "0"
    } else {
        significant
    };
    let mut numerator_text = significant.to_owned();
    let mut denominator_text = String::from("1");
    if parts.exp10 >= 0 {
        append_decimal_zeros(&mut numerator_text, u32::try_from(parts.exp10).ok()?)?;
    } else {
        append_decimal_zeros(&mut denominator_text, parts.exp10.unsigned_abs())?;
    }
    let digits = numerator_text.len().max(denominator_text.len());
    let width = decimal_work_width(digits, precision)?;
    let numerator = ApInt::from_string(width, &numerator_text, 10).ok()?;
    let denominator = ApInt::from_string(width, &denominator_text, 10).ok()?;
    Some((numerator, denominator))
}

fn append_decimal_zeros(text: &mut String, count: u32) -> Option<()> {
    let count = usize::try_from(count).ok()?;
    text.try_reserve(count).ok()?;
    for _ in 0..count {
        text.push('0');
    }
    Some(())
}

fn decimal_work_width(decimal_digits: usize, precision: u32) -> Option<u32> {
    let digits = u32::try_from(decimal_digits).ok()?;
    digits
        .checked_mul(4)?
        .checked_add(precision)?
        .checked_add(16)
}

fn encode_decimal_rational(
    semantics: ApFloatSemantics,
    negative: bool,
    numerator: ApInt,
    denominator: ApInt,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let bias = exponent_bias(semantics)?;
    let precision = semantics.precision();
    let mut exponent = rational_binary_exponent(&numerator, &denominator)?;
    let max_exponent = (1i32.checked_shl(exponent_bits(semantics)?)?).checked_sub(1)?;
    let exponent_field = exponent.checked_add(bias)?;
    if exponent_field <= 0 {
        return encode_decimal_subnormal(semantics, negative, numerator, denominator, rounding);
    }
    if exponent_field >= max_exponent {
        return Some(overflow_result(semantics, negative, rounding));
    }
    let shift = i32::try_from(precision.checked_sub(1)?)
        .ok()?
        .checked_sub(exponent)?;
    let mut scaled_numerator = numerator.clone();
    let mut scaled_denominator = denominator.clone();
    if shift >= 0 {
        scaled_numerator = apint_shl(&scaled_numerator, u32::try_from(shift).ok()?);
    } else {
        scaled_denominator = apint_shl(&scaled_denominator, shift.unsigned_abs());
    }
    let (mut significand, inexact) =
        round_apint_div(scaled_numerator, scaled_denominator, rounding, negative)?;
    if significand.uge(&ApInt::one_bit_set(significand.bit_width(), precision)) {
        significand = significand.checked_lshr(1)?;
        exponent = exponent.checked_add(1)?;
    }
    let exponent_field = exponent.checked_add(bias)?;
    if exponent_field >= max_exponent {
        return Some(overflow_result(semantics, negative, rounding));
    }
    let hidden = ApInt::one_bit_set(significand.bit_width(), precision.checked_sub(1)?);
    let fraction = significand.wrapping_sub(&hidden).try_zext_u128()?;
    let bits = pack_decimal_bits(
        semantics,
        negative,
        u64::try_from(exponent_field).ok()?,
        fraction,
        significand.try_zext_u128()?,
    )?;
    Some((
        ApFloat::from_bits_unchecked(semantics, &bits),
        status_from_inexact(inexact),
    ))
}

fn encode_decimal_subnormal(
    semantics: ApFloatSemantics,
    negative: bool,
    numerator: ApInt,
    denominator: ApInt,
    rounding: RoundingMode,
) -> Option<(ApFloat, ApFloatStatus)> {
    let bias = exponent_bias(semantics)?;
    let precision = semantics.precision();
    let fraction_bits = precision.checked_sub(1)?;
    let unit_exponent = 1i32
        .checked_sub(bias)?
        .checked_sub(i32::try_from(fraction_bits).ok()?)?;
    let mut scaled_numerator = numerator;
    let mut scaled_denominator = denominator;
    if unit_exponent <= 0 {
        scaled_numerator = apint_shl(&scaled_numerator, unit_exponent.unsigned_abs());
    } else {
        scaled_denominator = apint_shl(&scaled_denominator, u32::try_from(unit_exponent).ok()?);
    }
    let (significand, inexact) =
        round_apint_div(scaled_numerator, scaled_denominator, rounding, negative)?;
    let hidden = ApInt::one_bit_set(significand.bit_width(), fraction_bits);
    let (exponent, fraction, significand_bits) = if significand.uge(&hidden) {
        (1_u64, 0_u128, hidden.try_zext_u128()?)
    } else {
        let fraction = significand.try_zext_u128()?;
        (0_u64, fraction, fraction)
    };
    let bits = pack_decimal_bits(semantics, negative, exponent, fraction, significand_bits)?;
    Some((
        ApFloat::from_bits_unchecked(semantics, &bits),
        status_from_inexact(inexact),
    ))
}

fn exponent_bias(semantics: ApFloatSemantics) -> Option<i32> {
    match semantics {
        ApFloatSemantics::IeeeHalf => Some(15),
        ApFloatSemantics::Bfloat | ApFloatSemantics::IeeeSingle => Some(127),
        ApFloatSemantics::IeeeDouble => Some(1023),
        ApFloatSemantics::IeeeQuad | ApFloatSemantics::X87DoubleExtended => Some(16383),
        ApFloatSemantics::PpcDoubleDouble => None,
    }
}

fn exponent_bits(semantics: ApFloatSemantics) -> Option<u32> {
    match semantics {
        ApFloatSemantics::IeeeHalf => Some(5),
        ApFloatSemantics::Bfloat | ApFloatSemantics::IeeeSingle => Some(8),
        ApFloatSemantics::IeeeDouble => Some(11),
        ApFloatSemantics::IeeeQuad | ApFloatSemantics::X87DoubleExtended => Some(15),
        ApFloatSemantics::PpcDoubleDouble => None,
    }
}

fn rational_binary_exponent(numerator: &ApInt, denominator: &ApInt) -> Option<i32> {
    let num_bits = i32::try_from(numerator.active_bits()).ok()?;
    let den_bits = i32::try_from(denominator.active_bits()).ok()?;
    let mut exponent = num_bits.checked_sub(den_bits)?;
    if !rational_ge_power_of_two(numerator, denominator, exponent)? {
        exponent = exponent.checked_sub(1)?;
    }
    while rational_ge_power_of_two(numerator, denominator, exponent.checked_add(1)?)? {
        exponent = exponent.checked_add(1)?;
    }
    Some(exponent)
}

fn rational_ge_power_of_two(numerator: &ApInt, denominator: &ApInt, exponent: i32) -> Option<bool> {
    if exponent >= 0 {
        Some(numerator.uge(&apint_shl(denominator, u32::try_from(exponent).ok()?)))
    } else {
        Some(apint_shl(numerator, exponent.unsigned_abs()).uge(denominator))
    }
}

fn round_apint_div(
    numerator: ApInt,
    denominator: ApInt,
    rounding: RoundingMode,
    negative: bool,
) -> Option<(ApInt, bool)> {
    let width = numerator.bit_width();
    let divrem = numerator.udivrem(&denominator)?;
    let mut quotient = divrem.quotient().clone();
    let remainder = divrem.remainder();
    if remainder.is_zero() {
        return Some((quotient, false));
    }
    let twice_remainder = remainder.wrapping_add(remainder);
    let increment = match rounding {
        RoundingMode::NearestTiesToEven => {
            twice_remainder.ugt(&denominator)
                || (twice_remainder.eq_ap_int(&denominator) && quotient.bit(0))
        }
        RoundingMode::NearestTiesToAway => twice_remainder.uge(&denominator),
        RoundingMode::TowardZero => false,
        RoundingMode::TowardPositive => !negative,
        RoundingMode::TowardNegative => negative,
    };
    if increment {
        quotient = quotient.wrapping_add(&ApInt::from_words(width, &[1]));
    }
    Some((quotient, true))
}

fn apint_shl(value: &ApInt, amount: u32) -> ApInt {
    if amount == 0 {
        return value.clone();
    }
    if amount >= value.bit_width() {
        return ApInt::zero(value.bit_width());
    }
    match value.checked_shl(amount) {
        Some(shifted) => shifted,
        None => ApInt::zero(value.bit_width()),
    }
}

fn pack_decimal_bits(
    semantics: ApFloatSemantics,
    negative: bool,
    exponent: u64,
    fraction: u128,
    significand: u128,
) -> Option<Vec<u64>> {
    match semantics {
        ApFloatSemantics::IeeeHalf => {
            let sign = if negative { 1u64 << 15 } else { 0 };
            Some(vec![
                sign | (exponent << 10) | u64::try_from(fraction).ok()?,
            ])
        }
        ApFloatSemantics::Bfloat => {
            let sign = if negative { 1u64 << 15 } else { 0 };
            Some(vec![sign | (exponent << 7) | u64::try_from(fraction).ok()?])
        }
        ApFloatSemantics::IeeeSingle => {
            let sign = if negative { 1u64 << 31 } else { 0 };
            Some(vec![
                sign | (exponent << 23) | u64::try_from(fraction).ok()?,
            ])
        }
        ApFloatSemantics::IeeeDouble => {
            let sign = if negative { 1u64 << 63 } else { 0 };
            Some(vec![
                sign | (exponent << 52) | u64::try_from(fraction).ok()?,
            ])
        }
        ApFloatSemantics::IeeeQuad => {
            let sign = if negative { 0x8000_0000_0000_0000 } else { 0 };
            let low = u64::try_from(fraction & u128::from(u64::MAX)).ok()?;
            let high_fraction = u64::try_from(fraction >> 64).ok()?;
            Some(vec![low, sign | (exponent << 48) | high_fraction])
        }
        ApFloatSemantics::X87DoubleExtended => {
            let sign = if negative { 0x8000 } else { 0 };
            Some(vec![u64::try_from(significand).ok()?, sign | exponent])
        }
        ApFloatSemantics::PpcDoubleDouble => None,
    }
}

/// What `IEEEFloat::initFromF80LongDoubleAPInt` and then
/// `convertF80LongDoubleAPFloatToAPInt` make of an `x86_fp80` pattern. Upstream
/// keeps a category, an exponent and a significand, and writes the pattern from
/// them. llvmkit keeps the pattern, so it keeps that answer.
///
/// Two inputs come back changed. An exponent neither `0` nor `0x7fff` with a
/// clear integer bit is an unnormal, which upstream reads as a NaN and writes
/// with exponent `0x7fff`. Exponent `0` with the integer bit set is a
/// pseudo-denormal, read at exponent `-16382`, which is written back as biased
/// exponent `1`, because that integer bit is set.
fn x87_bits_as_read(bits: &ApInt) -> ApInt {
    const EXPONENT_LOW_BIT: u32 = 64;
    const EXPONENT_MASK: u64 = 0x7fff;
    let exponent = extract_bits_u64(bits, EXPONENT_LOW_BIT, 15);
    let integer_bit = bits.bit(63);
    let mut read = bits.clone();
    if exponent != 0 && exponent != EXPONENT_MASK && !integer_bit {
        read.set_bits(EXPONENT_LOW_BIT, EXPONENT_LOW_BIT + 15);
    } else if exponent == 0 && integer_bit {
        read.set_bit(EXPONENT_LOW_BIT);
    }
    read
}

fn quad_to_f64(bits: &ApInt) -> f64 {
    let words = bits.words();
    let low = words.first().copied().unwrap_or(0);
    let high = words.get(1).copied().unwrap_or(0);
    let sign = high & 0x8000_0000_0000_0000;
    let exp = (high >> 48) & 0x7fff;
    let frac_high = high & 0x0000_ffff_ffff_ffff;
    if exp == 0 {
        return f64::from_bits(sign);
    }
    if exp == 0x7fff {
        return if frac_high == 0 && low == 0 {
            f64::from_bits(sign | 0x7ff0_0000_0000_0000)
        } else {
            f64::NAN
        };
    }
    let f64_exp = i32::try_from(exp).unwrap_or(0) - 16383 + 1023;
    if f64_exp <= 0 {
        return f64::from_bits(sign);
    }
    if f64_exp >= 0x7ff {
        return f64::from_bits(sign | 0x7ff0_0000_0000_0000);
    }
    let frac = (frac_high << 4) | (low >> 60);
    f64::from_bits(sign | (u64::try_from(f64_exp).unwrap_or(0) << 52) | frac)
}

fn x87_to_f64(bits: &ApInt) -> f64 {
    let words = bits.words();
    let low = words.first().copied().unwrap_or(0);
    let high = words.get(1).copied().unwrap_or(0);
    let sign = if (high & 0x8000) == 0 {
        0
    } else {
        0x8000_0000_0000_0000
    };
    let exp = high & 0x7fff;
    let frac = low & 0x7fff_ffff_ffff_ffff;
    if exp == 0 {
        return f64::from_bits(sign);
    }
    if exp == 0x7fff {
        return if frac == 0 {
            f64::from_bits(sign | 0x7ff0_0000_0000_0000)
        } else {
            f64::NAN
        };
    }
    let f64_exp = i32::try_from(exp).unwrap_or(0) - 16383 + 1023;
    if f64_exp <= 0 {
        return f64::from_bits(sign);
    }
    if f64_exp >= 0x7ff {
        return f64::from_bits(sign | 0x7ff0_0000_0000_0000);
    }
    f64::from_bits(sign | (u64::try_from(f64_exp).unwrap_or(0) << 52) | (frac >> 11))
}

fn exponent_layout(semantics: ApFloatSemantics) -> (u32, u32) {
    match semantics {
        ApFloatSemantics::IeeeHalf => (10, 5),
        ApFloatSemantics::Bfloat => (7, 8),
        ApFloatSemantics::IeeeSingle => (23, 8),
        ApFloatSemantics::IeeeDouble => (52, 11),
        ApFloatSemantics::IeeeQuad => (112, 15),
        ApFloatSemantics::X87DoubleExtended => (64, 15),
        ApFloatSemantics::PpcDoubleDouble => (116, 11),
    }
}

fn fraction_bits(semantics: ApFloatSemantics) -> u32 {
    match semantics {
        ApFloatSemantics::IeeeHalf => 10,
        ApFloatSemantics::Bfloat => 7,
        ApFloatSemantics::IeeeSingle => 23,
        ApFloatSemantics::IeeeDouble => 52,
        ApFloatSemantics::IeeeQuad => 112,
        ApFloatSemantics::X87DoubleExtended => 63,
        ApFloatSemantics::PpcDoubleDouble => 116,
    }
}

fn quiet_nan_bit(semantics: ApFloatSemantics) -> u32 {
    match semantics {
        ApFloatSemantics::IeeeHalf => 9,
        ApFloatSemantics::Bfloat => 6,
        ApFloatSemantics::IeeeSingle => 22,
        ApFloatSemantics::IeeeDouble => 51,
        ApFloatSemantics::IeeeQuad => 111,
        ApFloatSemantics::X87DoubleExtended => 62,
        ApFloatSemantics::PpcDoubleDouble => 115,
    }
}

fn extract_bits_u64(bits: &ApInt, lo: u32, count: u32) -> u64 {
    let mut out = 0u64;
    let mut i = 0u32;
    while i < count && i < 64 {
        if bits.bit(lo + i) {
            out |= 1u64 << i;
        }
        i += 1;
    }
    out
}

fn has_fraction_bits(bits: &ApInt, count: u32) -> bool {
    let mut i = 0u32;
    while i < count {
        if bits.bit(i) {
            return true;
        }
        i += 1;
    }
    false
}

fn half_to_f64(raw: u16) -> f64 {
    let sign = if (raw & 0x8000) != 0 { -1.0 } else { 1.0 };
    let exp = (raw >> 10) & 0x1f;
    let frac = raw & 0x03ff;
    if exp == 0 {
        if frac == 0 {
            sign * 0.0
        } else {
            sign * f64::from(frac) * f64::from(2).powi(-24)
        }
    } else if exp == 0x1f {
        if frac == 0 {
            sign * f64::INFINITY
        } else {
            f64::NAN
        }
    } else {
        sign * (1.0 + f64::from(frac) / 1024.0) * f64::from(2).powi(i32::from(exp) - 15)
    }
}
