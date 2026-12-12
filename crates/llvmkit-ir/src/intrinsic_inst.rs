//! Intrinsic call views. Mirrors `llvm/lib/IR/IntrinsicInst.cpp` wrappers.

use super::attributes::MemoryEffects;
use super::capability::{Capability, CapabilityOf, Mutable};
use super::error::{IrError, IrResult};
use super::instructions::CallInst;
use super::intrinsics::{IntrinsicDescriptor, IntrinsicId, descriptor_for_callee};
use super::marker::{Dyn, ReturnMarker};
use super::module::ModuleBrand;
use super::value::Value;
use super::value_id::IntrinsicInstId;
use crate::Branded;

/// A call whose callee is a generated LLVM intrinsic declaration.
///
/// `C` is the [`Capability`] of the wrapped call (D8).
#[derive(Branded)]
pub struct IntrinsicInst<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability = Mutable> {
    call: CallInst<'ctx, R, B, C>,
    id: IntrinsicId,
}

/// Memory intrinsic call wrapper for `llvm.memcpy`, `llvm.memmove`, and `llvm.memset`.
#[derive(Branded)]
pub struct MemIntrinsic<'ctx, B: ModuleBrand, R: ReturnMarker = Dyn, C: Capability = Mutable> {
    inner: IntrinsicInst<'ctx, R, B, C>,
}

/// Lifetime intrinsic call wrapper for `llvm.lifetime.start/end`.
#[derive(Branded)]
pub struct LifetimeIntrinsic<'ctx, B: ModuleBrand, R: ReturnMarker = Dyn, C: Capability = Mutable> {
    inner: IntrinsicInst<'ctx, R, B, C>,
}

impl<R: ReturnMarker, B: ModuleBrand, C: Capability> CapabilityOf for IntrinsicInst<'_, R, B, C> {
    type Capability = C;
}
impl<B: ModuleBrand, R: ReturnMarker, C: Capability> CapabilityOf for MemIntrinsic<'_, B, R, C> {
    type Capability = C;
}
impl<B: ModuleBrand, R: ReturnMarker, C: Capability> CapabilityOf
    for LifetimeIntrinsic<'_, B, R, C>
{
    type Capability = C;
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> IntrinsicInst<'ctx, R, B, C> {
    /// Return `Some` when `call` targets a generated intrinsic declaration.
    #[inline]
    pub fn from_call(call: CallInst<'ctx, R, B, C>) -> Option<Self> {
        let id = descriptor_for_callee(call.callee())?.id();
        Some(Self { call, id })
    }

    /// Convert a call to an intrinsic view, rejecting ordinary calls.
    #[inline]
    pub fn try_from_call(call: CallInst<'ctx, R, B, C>) -> IrResult<Self> {
        Self::from_call(call).ok_or(IrError::InvalidOperation {
            message: "call is not an intrinsic",
        })
    }

    /// Return the underlying call instruction.
    #[inline]
    pub fn call(self) -> CallInst<'ctx, R, B, C> {
        self.call
    }

    /// Generated intrinsic ID.
    #[inline]
    pub const fn intrinsic_id(self) -> IntrinsicId {
        self.id
    }

    /// Whether this call is a lifetime start or end marker.
    pub fn is_lifetime_start_or_end(self) -> bool {
        matches!(
            self.id,
            IntrinsicId::LIFETIME_START | IntrinsicId::LIFETIME_END
        )
    }

    /// Whether LLVM allows transformations to drop this intrinsic's uses.
    /// Mirrors `User::isDroppable` in `User.cpp`.
    pub fn is_droppable(self) -> bool {
        matches!(
            self.id,
            IntrinsicId::ASSUME
                | IntrinsicId::PSEUDOPROBE
                | IntrinsicId::EXPERIMENTAL_NOALIAS_SCOPE_DECL
        )
    }

    /// Storable, module-tagged [`IntrinsicInstId<R>`](crate::IntrinsicInstId)
    /// for this call (0.0.4) — the id its builder handed back,
    /// re-mintable from a handle recovered through
    /// [`Module::resolve`](crate::Module::resolve).
    ///
    /// Note this is the *instruction* id, not the intrinsic's identity: that
    /// is [`intrinsic_id`](Self::intrinsic_id), which `id` used to alias. The
    /// alias was retired in cycle B so that `.id()` means exactly one thing —
    /// "the storable id of this handle" — across the whole surface.
    #[inline]
    pub fn id(self) -> IntrinsicInstId<R, B> {
        // Internal: the id takes the call's own module tag.
        IntrinsicInstId::from_raw(
            self.call.to_erased().module().id(),
            self.call.slot_trusting_same_module(),
        )
    }

    /// Generated descriptor matched from the callee declaration.
    #[inline]
    pub fn descriptor(self) -> IrResult<IntrinsicDescriptor<'ctx, B, C>> {
        let descriptor =
            descriptor_for_callee(self.call.callee()).ok_or(IrError::InvalidOperation {
                message: "call is not an intrinsic",
            })?;
        if descriptor.id() != self.id {
            return Err(IrError::IntrinsicSignatureMismatch {
                name: self.id.base_name().to_owned(),
            });
        }
        Ok(descriptor)
    }

    /// Whether the generated intrinsic record is marked commutative.
    #[inline]
    pub fn is_commutative(self) -> bool {
        self.intrinsic_id().is_commutative()
    }

    /// Whether the generated intrinsic may throw.
    #[inline]
    pub fn may_throw(self) -> bool {
        self.intrinsic_id().may_throw()
    }

    /// Generated memory effects for this intrinsic.
    #[inline]
    pub fn memory_effects(self) -> MemoryEffects {
        self.intrinsic_id().memory_effects()
    }

    /// Return value, or `None` for void-returning intrinsic calls.
    #[inline]
    pub fn return_value(self) -> Option<Value<'ctx, B, C>> {
        self.call.return_value()
    }
}

impl<'ctx, B, R, C> MemIntrinsic<'ctx, B, R, C>
where
    B: ModuleBrand + 'ctx,
    R: ReturnMarker,
    C: Capability,
{
    /// Narrow an intrinsic view to a memory intrinsic wrapper.
    #[inline]
    pub fn try_from_intrinsic(inner: IntrinsicInst<'ctx, R, B, C>) -> IrResult<Self> {
        match inner.intrinsic_id() {
            id if id == IntrinsicId::MEMCPY
                || id == IntrinsicId::MEMMOVE
                || id == IntrinsicId::MEMSET
                || id.base_name() == "llvm.memcpy.inline"
                || id.base_name() == "llvm.memset.inline" =>
            {
                Ok(Self { inner })
            }
            _ => Err(IrError::InvalidOperation {
                message: "intrinsic is not a memory intrinsic",
            }),
        }
    }

    /// Return the underlying intrinsic view.
    #[inline]
    pub fn inner(&self) -> &IntrinsicInst<'ctx, R, B, C> {
        &self.inner
    }

    /// Return the underlying call instruction.
    #[inline]
    pub fn call(&self) -> CallInst<'ctx, R, B, C> {
        self.inner.call()
    }
}

impl<'ctx, B, R, C> LifetimeIntrinsic<'ctx, B, R, C>
where
    B: ModuleBrand + 'ctx,
    R: ReturnMarker,
    C: Capability,
{
    /// Narrow an intrinsic view to a lifetime intrinsic wrapper.
    #[inline]
    pub fn try_from_intrinsic(inner: IntrinsicInst<'ctx, R, B, C>) -> IrResult<Self> {
        match inner.intrinsic_id() {
            id if id == IntrinsicId::LIFETIME_START || id == IntrinsicId::LIFETIME_END => {
                Ok(Self { inner })
            }
            _ => Err(IrError::InvalidOperation {
                message: "intrinsic is not a lifetime intrinsic",
            }),
        }
    }

    /// Return the underlying intrinsic view.
    #[inline]
    pub fn inner(&self) -> &IntrinsicInst<'ctx, R, B, C> {
        &self.inner
    }

    /// Return the underlying call instruction.
    #[inline]
    pub fn call(&self) -> CallInst<'ctx, R, B, C> {
        self.inner.call()
    }
}

/// Whether lowering `id` can produce a real function call.
///
/// Mirrors `IntrinsicInst::mayLowerToFunctionCall` (`lib/IR/IntrinsicInst.cpp`),
/// case for case and in its own order. Upstream's `switch` answers `true` for
/// the ObjC ARC family listed below and `false` from its `default:` — every
/// other generated intrinsic, target-specific ones included, reaches that
/// `default:` and is `false` here for want of a match in the table.
///
/// `Verifier::visitIntrinsicCall` gates its funclet-token rule on this
/// predicate, and `Verifier::visitEHPadPredecessors` uses it to let a
/// `nounwind` intrinsic `invoke` cross a funclet edge without a `"funclet"`
/// bundle.
pub fn may_lower_to_function_call(id: IntrinsicId) -> bool {
    /// Upstream's `case` labels, in upstream's order.
    const LOWERS_TO_CALL: &[IntrinsicId] = &[
        IntrinsicId::OBJC_AUTORELEASE,
        IntrinsicId::OBJC_AUTORELEASEPOOLPOP,
        IntrinsicId::OBJC_AUTORELEASEPOOLPUSH,
        IntrinsicId::OBJC_AUTORELEASERETURNVALUE,
        IntrinsicId::OBJC_COPYWEAK,
        IntrinsicId::OBJC_DESTROYWEAK,
        IntrinsicId::OBJC_INITWEAK,
        IntrinsicId::OBJC_LOADWEAK,
        IntrinsicId::OBJC_LOADWEAKRETAINED,
        IntrinsicId::OBJC_MOVEWEAK,
        IntrinsicId::OBJC_RELEASE,
        IntrinsicId::OBJC_RETAIN,
        IntrinsicId::OBJC_RETAINAUTORELEASE,
        IntrinsicId::OBJC_RETAINAUTORELEASERETURNVALUE,
        IntrinsicId::OBJC_RETAINAUTORELEASEDRETURNVALUE,
        IntrinsicId::OBJC_RETAINBLOCK,
        IntrinsicId::OBJC_STORESTRONG,
        IntrinsicId::OBJC_STOREWEAK,
        IntrinsicId::OBJC_UNSAFECLAIMAUTORELEASEDRETURNVALUE,
        IntrinsicId::OBJC_RETAINEDOBJECT,
        IntrinsicId::OBJC_UNRETAINEDOBJECT,
        IntrinsicId::OBJC_UNRETAINEDPOINTER,
        IntrinsicId::OBJC_RETAIN_AUTORELEASE,
        IntrinsicId::OBJC_SYNC_ENTER,
        IntrinsicId::OBJC_SYNC_EXIT,
    ];
    LOWERS_TO_CALL.contains(&id)
}
