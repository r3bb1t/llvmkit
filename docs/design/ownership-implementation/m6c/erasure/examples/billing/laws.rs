//! A typed policy adapter for plain integer addition. Only the two inputs
//! are eligible in this experiment. No authority to create or insert IR.
use llvmkit_ir::{
    BinaryOpcode, DynBrand, FoldWriter, IntDyn, IntValue, IntValueId, IntWidth, IntoIntValue,
    IrBuilderFolder, IrResult, Module, OverflowFlags,
};
use std::marker::PhantomData;

type Invariant<'a> = PhantomData<fn(&'a ()) -> &'a ()>;

pub struct Add<'q> {
    zero_rhs: bool,
    token: Invariant<'q>,
}
pub struct Candidate<'q>(Side, Invariant<'q>);
pub struct Recognized<'q>(Candidate<'q>);
pub struct Substitution<'q>(Candidate<'q>);
enum Side {
    Left,
    Right,
}

pub enum Fold<'q> {
    Recognized(Recognized<'q>),
    Custom(Substitution<'q>),
    Decline,
}

impl<'q> Add<'q> {
    pub fn lhs(&self) -> Candidate<'q> {
        Candidate(Side::Left, self.token)
    }
    pub fn rhs(&self) -> Candidate<'q> {
        Candidate(Side::Right, self.token)
    }
    pub fn rhs_is_zero(&self) -> bool {
        self.zero_rhs
    }
    pub fn recognized_add_zero(&self) -> Option<Recognized<'q>> {
        self.zero_rhs.then(|| Recognized(self.lhs()))
    }
    pub fn custom_substitution(&self, x: Candidate<'q>) -> Substitution<'q> {
        Substitution(x)
    }
}

pub trait Policy: Clone {
    fn choose<'q>(&self, add: Add<'q>) -> Fold<'q>;
}

// Reply stays inside its invocation even when the policy is called recursively.
fn choose(zero_rhs: bool, f: impl for<'q> FnOnce(Add<'q>) -> Fold<'q>) -> Option<Side> {
    match f(Add {
        zero_rhs,
        token: PhantomData,
    }) {
        Fold::Recognized(Recognized(x)) | Fold::Custom(Substitution(x)) => Some(x.0),
        Fold::Decline => None,
    }
}

#[derive(Clone)]
pub(super) struct Adapter<P> {
    policy: P,
    zero: IntValueId<IntDyn, DynBrand>,
}

impl<P> Adapter<P> {
    // Capture the authoritative i32 zero once. Never trust a supplied ID to be zero.
    pub(super) fn new(m: &Module<DynBrand>, policy: P) -> IrResult<Self> {
        let zero = m
            .i32_type()
            .const_zero()
            .into_int_value(m.into())?
            .id()
            .as_dyn();
        Ok(Self { policy, zero })
    }
}

impl<'m, P: Policy> IrBuilderFolder<'m, DynBrand> for Adapter<P> {
    fn fold_int_bin_op_no_wrap<W: IntWidth>(
        &self,
        _: FoldWriter<'_, DynBrand>,
        op: BinaryOpcode,
        left: IntValue<'m, W, DynBrand>,
        right: IntValue<'m, W, DynBrand>,
        flags: OverflowFlags,
    ) -> IrResult<Option<IntValue<'m, W, DynBrand>>> {
        if op != BinaryOpcode::Add || flags != OverflowFlags::default() {
            return Ok(None);
        }
        let answer = choose(right.id().as_dyn() == self.zero, |q| self.policy.choose(q));
        Ok(answer.map(|side| match side {
            Side::Left => left,
            Side::Right => right,
        }))
    }
}
