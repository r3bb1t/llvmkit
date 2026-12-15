//! Type-level function signature schemas and typed function facade.
//!
//! The traits in this module describe logical LLVM IR signatures using
//! lifetime-free Rust schema tokens. Concrete values produced from those
//! schemas remain branded by the originating module through `'ctx` and `B`,
//! and carry the capability `C` of the handle they were read through.
//! Derived struct schemas can therefore map a Rust type such as
//! `WindowPlacement` to a branded `WindowPlacementValue<'ctx, B, C>` wrapper
//! without erasing module identity.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

use super::layout_token::LayoutToken;
use super::value_id::ViewIn;
use crate::CrateOnly;
use crate::addr_space::Space;
use crate::argument::Argument;
use crate::basic_block::BasicBlock;
use crate::block_params::BlockParamsSeal;
use crate::block_state::Unterminated;
use crate::capability::{CanMutate, Capability, CapabilityOf, Mutable, ReadOnly};
use crate::derived_types::PointerType;
use crate::error::{IrError, IrResult, TypeKindLabel};
use crate::float_kind::{Bfloat, Fp128, Half, IntoFloatValue, PpcFp128, X86Fp80};
use crate::function::{FunctionValue, IntoCallee};
use crate::int_width::{IntoIntValue, Width};
use crate::ir_builder::{IrBuilder, Unpositioned, constant_folder::ConstantFolder};
use crate::marker::{Ptr, ReturnMarker};
use crate::module::{ModuleBrand, ModuleRef, PublicationAuthority};
use crate::struct_schema::MintPlan;
use crate::r#type::{Type, TypeKind};
use crate::value::{FloatValue, IntValue, IntoPointerValue, PointerValue, Value, ValueSlotAccess};
use crate::value_id::{TypedFunctionId, TypedVarArgsFunctionId};

/// A signature may be requested on its own or as part of a value
/// publication that needs a fresh revision after the last registration.
pub(crate) enum SignatureTarget {
    TypeOnly,
    PublishValue,
}

/// What minting signature `Ret (Params...)` would answer, creating nothing: one
/// plan over the return and every parameter, in the order
/// [`FunctionReturn::ir_type`] and [`FunctionParamList::ir_types`] mint them, so
/// a later planned refusal leaves no earlier struct behind. Return whether
/// this signature would register a named type or first hold an existing
/// name. A custom schema can also request a separate registration during
/// its callback.
pub(crate) fn plan_signature_mint<'ctx, Ret, Params, B>(
    module: ModuleRef<'ctx, B, ReadOnly>,
    authority: PublicationAuthority<'_, 'ctx>,
    target: SignatureTarget,
) -> IrResult<bool>
where
    Ret: FunctionReturn,
    Params: FunctionParamList,
    B: ModuleBrand + 'ctx,
{
    plan_signature_with_arguments::<Ret, Params, B>(module, authority, target, None)
}

/// When an indirect call supplies erased arguments, compare them to the
/// built-in parameter schemas while registration is still a plan. The
/// final signature check also covers custom parameter callbacks.
pub(super) fn plan_signature_with_arguments<'ctx, Ret, Params, B>(
    module: ModuleRef<'ctx, B, ReadOnly>,
    authority: PublicationAuthority<'_, 'ctx>,
    target: SignatureTarget,
    arguments: Option<&LoweredCallArguments>,
) -> IrResult<bool>
where
    Ret: FunctionReturn,
    Params: FunctionParamList,
    B: ModuleBrand + 'ctx,
{
    let mut plan = MintPlan::new(authority);
    Ret::plan_mint(module, &mut plan, CrateOnly(()))?;
    Params::plan_mints(module, &mut plan, arguments, CrateOnly(()))?;
    if !plan.changes_schema() {
        return Ok(false);
    }
    module
        .module()
        .check_signature_capacity(plan.registrations(), target)?;
    Ok(true)
}

/// Preflight a typed declaration or call before its first semantic write.
/// The concrete return marker is checked separately at the boundary that
/// introduces it. The schema here can be implemented downstream.
pub(super) fn check_schema<Ret: FunctionReturn, Params: FunctionParamList, B: ModuleBrand>(
    signature: crate::FunctionType<'_, B, impl Capability>,
) -> IrResult<()> {
    let got = signature.params().len();
    if u32::try_from(got) != Ok(Params::ARITY) {
        return Err(IrError::FunctionParameterCountMismatch {
            expected: Params::ARITY,
            got,
        });
    }
    let result = signature.return_type();
    if !Ret::matches_ir_type(result) {
        return Err(IrError::ReturnTypeMismatch {
            expected: Ret::expected_kind_label(),
            got: result.kind_label(),
        });
    }
    Ok(())
}

#[doc(hidden)]
pub mod token {
    use core::marker::PhantomData;

    /// A callback borrows the exact input validated for its schema.
    /// The fields are private. A downstream implementation can read its
    /// input but cannot replace it or use another schema's unchecked wrap.
    #[derive(Debug)]
    pub struct ValidatedFunctionParams<Schema, Input> {
        input: Input,
        schema: PhantomData<fn(Schema) -> Schema>,
    }

    impl<Schema, Input: Copy> ValidatedFunctionParams<Schema, Input> {
        pub(crate) fn new(input: Input) -> Self {
            Self {
                input,
                schema: PhantomData,
            }
        }

        pub fn input(&self) -> Input {
            self.input
        }
    }

    /// The result of an admitted call, bound to its return schema.
    /// A block argument and a call result both carry a raw `Value`, so
    /// these two witnesses must also distinguish their roles.
    #[derive(Debug)]
    pub struct ValidatedCallResult<Schema, Input> {
        input: Input,
        schema: PhantomData<fn(Schema) -> Schema>,
    }

    impl<Schema, Input: Copy> ValidatedCallResult<Schema, Input> {
        pub(crate) fn new(input: Input) -> Self {
            Self {
                input,
                schema: PhantomData,
            }
        }

        pub fn input(&self) -> Input {
            self.input
        }
    }
}

use token::ValidatedFunctionParams;

/// A short signature-construction loan for open parameter and return
/// schemas. Implementations can inspect existing types or delegate to
/// another schema. They cannot acquire a layout editor or rename a type.
/// Only a declaration, type writer or builder can lend this authority.
/// The writer loan is shorter than the returned types' module lifetime.
/// Carry it in the object itself, since a callback can swap two mutable
/// references' contents even if it cannot keep either reference.
#[derive(crate::Branded)]
#[branded(Debug)]
pub struct SignatureTypes<'loan, 'ctx, B: ModuleBrand> {
    owner: ModuleRef<'ctx, B>,
    authority: PublicationAuthority<'loan, 'ctx>,
}

impl<'loan, 'ctx, B: ModuleBrand + 'ctx> SignatureTypes<'loan, 'ctx, B> {
    pub(super) fn new(
        owner: ModuleRef<'ctx, B>,
        authority: PublicationAuthority<'loan, 'ctx>,
    ) -> IrResult<Self> {
        if owner.id() != authority.core().id() {
            return Err(IrError::ForeignLayoutToken);
        }
        Ok(Self { owner, authority })
    }

    /// Built-in struct parameters and returns can register a layout.
    /// The open callback itself only receives a view or delegates.
    pub(super) fn struct_type<S: crate::StructSchema>(
        &mut self,
    ) -> IrResult<Type<'ctx, B, ReadOnly>> {
        Ok(self.owner.mint_layout::<S>(self.authority)?.read_only())
    }

    /// Inspect types at the capability of a reader.
    pub fn as_view(&self) -> crate::ModuleView<'ctx, B> {
        self.owner.as_view()
    }
}

/// Lifetime-free schema token for a function return type.
pub trait FunctionReturn: Sized + 'static {
    /// Return-marker typestate used by [`FunctionValue`] and [`IrBuilder`].
    type Marker: ReturnMarker;

    /// Construct the LLVM return type. A struct schema may need to
    /// declare a type here. Other schemas read through [`SignatureTypes::as_view`].
    fn ir_type<'ctx, B>(
        module: &mut SignatureTypes<'_, 'ctx, B>,
    ) -> IrResult<Type<'ctx, B, ReadOnly>>
    where
        B: ModuleBrand + 'ctx;

    /// What [`ir_type`](Self::ir_type) would answer, creating nothing. Only a
    /// struct schema's type can be refused.
    #[doc(hidden)]
    fn plan_mint<'ctx, B>(
        _module: ModuleRef<'ctx, B, ReadOnly>,
        _plan: &mut MintPlan,
        _token: CrateOnly,
    ) -> IrResult<()>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(())
    }

    /// Check whether an existing raw return type matches this schema.
    fn matches_ir_type<'ctx, B, C: Capability>(ty: Type<'ctx, B, C>) -> bool
    where
        B: ModuleBrand + 'ctx;

    /// Keep `ty` as this schema says it is, now that the whole signature has
    /// passed. Only a struct schema has a name to hold.
    #[doc(hidden)]
    fn hold_ir_type<'ctx, B, C: Capability>(_ty: Type<'ctx, B, C>, _token: CrateOnly)
    where
        B: ModuleBrand + 'ctx,
    {
    }

    /// Diagnostic kind label expected by this schema.
    fn expected_kind_label() -> TypeKindLabel;

    /// Branded result handle of a typed call to a callee with this
    /// return schema, at the call's capability `C`: `()` for void,
    /// `IntValue<'ctx, i32, B, C>` for `i32`, `S::Value<'ctx, B, C>` for a
    /// struct schema, etc.
    type CallResult<'ctx, B: ModuleBrand + 'ctx, C: Capability>;

    /// Wrap a raw call result. The token is only minted by this crate
    /// after the callee schema was validated
    /// (`TypedFunctionValue::try_from_function`), so the unchecked
    /// wraps below cannot mistype.
    fn call_result_from_value<'ctx, B, C: Capability>(
        validated: &token::ValidatedCallResult<Self, Value<'ctx, B, C>>,
    ) -> Self::CallResult<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx;
}

/// Lifetime-free schema token for one function parameter.
pub trait FunctionParam: Sized + 'static {
    /// Branded IR value returned by [`TypedFunctionValue::params`].
    type Value<'ctx, B: ModuleBrand + 'ctx, C: Capability>;

    /// Construct this schema's LLVM IR parameter type in `module`; see
    /// [`FunctionReturn::ir_type`].
    fn ir_type<'ctx, B>(
        module: &mut SignatureTypes<'_, 'ctx, B>,
    ) -> IrResult<Type<'ctx, B, ReadOnly>>
    where
        B: ModuleBrand + 'ctx;

    /// What [`ir_type`](Self::ir_type) would answer, creating nothing; see
    /// [`FunctionReturn::plan_mint`].
    #[doc(hidden)]
    fn plan_mint<'ctx, B>(
        _module: ModuleRef<'ctx, B, ReadOnly>,
        _plan: &mut MintPlan,
        _argument: Option<(usize, Type<'ctx, B, ReadOnly>)>,
        _token: CrateOnly,
    ) -> IrResult<()>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(())
    }

    /// Keep `arg`'s type as this schema says it is; see
    /// [`FunctionReturn::hold_ir_type`].
    #[doc(hidden)]
    fn hold_argument<'ctx, B>(_arg: Argument<'ctx, B, ReadOnly>, _token: CrateOnly)
    where
        B: ModuleBrand + 'ctx,
    {
    }

    /// Validate that a raw argument can be represented by [`Self::Value`].
    /// Validation only reads, so the argument is [`ReadOnly`]: a function of
    /// any capability is validated through it.
    fn validate_argument<'ctx, B>(arg: Argument<'ctx, B, ReadOnly>) -> IrResult<()>
    where
        B: ModuleBrand + 'ctx;

    /// Convert a previously-validated raw argument into the branded value.
    /// The validation capability is only created by this crate after
    /// [`TypedFunctionValue::try_from_function`] succeeds, so safe downstream
    /// code cannot bypass the facade's type checks.
    fn value_from_argument<'ctx, B, C: Capability>(
        validated: &ValidatedFunctionParams<Self, Argument<'ctx, B, C>>,
    ) -> Self::Value<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx;

    /// Convert a previously-validated raw [`Value`] into the branded value —
    /// the [`Value`]-sourced analog of [`Self::value_from_argument`]. A
    /// block's parameters are its leading head-phi *results* (plain
    /// [`Value`]s), not [`Argument`]s, so the typed block constructor
    /// [`crate::IrBuilder::append_block_typed`] wraps each head-phi through
    /// this method. Reuses `from_value_unchecked` exactly as
    /// [`Self::value_from_argument`] does (that method is precisely this one
    /// applied to `arg.as_erased()`), and carries the same capability gate:
    /// the token is only minted by this crate after the phi types were built
    /// from this schema, so the unchecked wrap cannot mistype and safe
    /// downstream code cannot reach it.
    fn value_from_value<'ctx, B, C: Capability>(
        validated: &ValidatedFunctionParams<Self, Value<'ctx, B, C>>,
    ) -> Self::Value<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx;
}

/// Lifetime-free tuple schema for a function's parameter list.
pub trait FunctionParamList: Sized + 'static {
    /// Number of parameters represented by this tuple schema.
    const ARITY: u32;

    /// Branded tuple returned by [`TypedFunctionValue::params`].
    type Values<'ctx, B: ModuleBrand + 'ctx, C: Capability>;

    /// Construct the LLVM IR parameter type list in tuple order.
    fn ir_types<'ctx, B>(
        module: &mut SignatureTypes<'_, 'ctx, B>,
    ) -> IrResult<Vec<Type<'ctx, B, ReadOnly>>>
    where
        B: ModuleBrand + 'ctx;

    /// What [`ir_types`](Self::ir_types) would answer, creating nothing.
    #[doc(hidden)]
    fn plan_mints<'ctx, B>(
        _module: ModuleRef<'ctx, B, ReadOnly>,
        _plan: &mut MintPlan,
        _arguments: Option<&LoweredCallArguments>,
        _token: CrateOnly,
    ) -> IrResult<()>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(())
    }

    /// Validate every raw argument in declaration order. Validation only
    /// reads, so the function is [`ReadOnly`]: a facade of any capability is
    /// validated through it.
    fn validate<'ctx, R, B>(function: FunctionValue<'ctx, R, B, ReadOnly>) -> IrResult<()>
    where
        R: ReturnMarker,
        B: ModuleBrand + 'ctx;

    /// Keep every argument's type as its schema says it is, now that
    /// [`validate`](Self::validate) has passed them all.
    #[doc(hidden)]
    fn hold<'ctx, R, B>(
        _function: FunctionValue<'ctx, R, B, ReadOnly>,
        _token: CrateOnly,
    ) -> IrResult<()>
    where
        R: ReturnMarker,
        B: ModuleBrand + 'ctx,
    {
        Ok(())
    }

    /// Return typed parameter values in declaration order.
    /// The validation capability is only created by this crate after the raw
    /// function has passed arity and per-parameter checks.
    fn values<'ctx, R, B, C: Capability>(
        function: &ValidatedFunctionParams<Self, FunctionValue<'ctx, R, B, C>>,
    ) -> Self::Values<'ctx, B, C>
    where
        R: ReturnMarker,
        B: ModuleBrand + 'ctx;

    /// Return typed parameter values sourced from a block's leading head-phi
    /// result [`Value`]s (declaration order) — the block-argument analog of
    /// [`Self::values`], which sources from a function's [`Argument`]s.
    /// `phi_values[i]` must be the head-phi built for parameter `i` from this
    /// schema's [`Self::ir_types`]; [`crate::IrBuilder::append_block_typed`]
    /// establishes that arity and ordering (one phi per `ir_types` entry, in
    /// order) before minting the capability token, so the per-position
    /// unchecked wraps cannot mistype.
    fn values_from_phi_values<'ctx, B, C: Capability>(
        phi_values: &ValidatedFunctionParams<Self, &[Value<'ctx, B, C>]>,
    ) -> Self::Values<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx;
}

/// Rust function-pointer schema facade.
pub trait FunctionSignature: Sized + 'static {
    type Ret: FunctionReturn;
    type Params: FunctionParamList;
}

/// Function handle whose return and parameter schema are both known at compile time.
///
/// `C` is the handle's [`Capability`] (D8), the capability of the function it
/// wraps.
pub struct TypedFunctionValue<'ctx, Ret, Params, B: ModuleBrand, C: Capability = Mutable>
where
    Ret: FunctionReturn,
    Params: FunctionParamList,
{
    function: FunctionValue<'ctx, Ret::Marker, B, C>,
    _ret: PhantomData<Ret>,
    _params: PhantomData<Params>,
}

impl<'ctx, Ret, Params, B, C> Clone for TypedFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<'ctx, Ret, Params, B, C> Copy for TypedFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
}

impl<'ctx, Ret, Params, B, C> PartialEq for TypedFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.function == other.function
    }
}

impl<'ctx, Ret, Params, B, C> Eq for TypedFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
}

impl<'ctx, Ret, Params, B, C> Hash for TypedFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.function.hash(state);
    }
}

impl<'ctx, Ret, Params, B, C> fmt::Debug for TypedFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TypedFunctionValue")
            .field("function", &self.function)
            .finish()
    }
}

impl<Ret, Params, B, C> CapabilityOf for TypedFunctionValue<'_, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    type Capability = C;
}

impl<'ctx, Ret, Params, B, C> TypedFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand + 'ctx,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    /// Wrap an existing raw function after validating the complete schema.
    /// The facade keeps the function's capability.
    /// Re-admit a retained handle before invoking any schema callbacks.
    pub fn try_from_function(function: FunctionValue<'ctx, Ret::Marker, B, C>) -> IrResult<Self> {
        function.as_erased().live_data()?;
        Self::try_from_live_function(function)
    }

    /// The caller just admitted the function or resolved its ID.
    pub(super) fn try_from_live_function(
        function: FunctionValue<'ctx, Ret::Marker, B, C>,
    ) -> IrResult<Self> {
        if function.signature().is_var_arg() {
            return Err(IrError::UnexpectedVarArgsSignature);
        }
        check_schema::<Ret, Params, _>(function.signature())?;
        Self::from_checked_signature(function)
    }

    /// The caller checked the signature, including the variadic flag.
    /// These hooks need an actual function and can still refuse a typed view.
    pub(super) fn from_checked_signature(
        function: FunctionValue<'ctx, Ret::Marker, B, C>,
    ) -> IrResult<Self> {
        let return_type = function.return_type();
        Params::validate(function.read_only())?;
        // A downstream schema callback can interrupt this owner. Check
        // again before retaining types and issuing new evidence.
        function.module.module().require_coherent()?;
        // The whole signature has passed, and the id this answers with carries
        // no capability, so a read-only check reaches a mutable view
        // (`docs/divergences.md` D23).
        Ret::hold_ir_type(return_type, CrateOnly(()));
        Params::hold(function.read_only(), CrateOnly(()))?;
        Ok(Self {
            function,
            _ret: PhantomData,
            _params: PhantomData,
        })
    }

    /// Storable, module-tagged [`TypedFunctionId<Ret, Params>`] for this
    /// function (0.0.4), resolvable via
    /// [`Module::resolve`](crate::Module::resolve) /
    /// [`Module::try_view`](crate::Module::try_view). The full schema rides on
    /// the id, so the view re-mints this facade rather than a raw
    /// [`FunctionValue`].
    #[inline]
    pub fn id(self) -> TypedFunctionId<Ret, Params, B> {
        // Internal: the id takes the function's own module tag.
        TypedFunctionId::from_raw(
            self.function.module.id(),
            self.function.slot_trusting_same_module(),
        )
    }

    /// Return the underlying return-typed function handle, at this facade's
    /// capability.
    #[inline]
    pub fn as_function(self) -> FunctionValue<'ctx, Ret::Marker, B, C> {
        self.function
    }

    /// Append a basic block to this function.
    #[inline]
    pub fn append_basic_block<Name>(
        self,
        layout: &mut LayoutToken<'ctx, B>,
        name: Name,
    ) -> IrResult<BasicBlock<'ctx, Ret::Marker, Unterminated, B>>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.function.append_basic_block(layout, name)
    }

    /// Construct a builder whose return typestate matches this function.
    #[inline]
    pub fn builder<'m>(
        self,
        key: &'m mut crate::LayoutToken<'ctx, B>,
    ) -> IrBuilder<'m, 'ctx, B, ConstantFolder, Unpositioned, Ret::Marker>
    where
        C: CanMutate,
    {
        IrBuilder::new_for::<Ret::Marker>(key)
    }
}

impl<'ctx, Ret, Params, B, C> TypedFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand + 'ctx,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    /// Return typed parameter values in declaration order, at the facade's
    /// capability (D8): navigation from the function keeps what it holds.
    #[inline]
    pub fn params(self) -> Params::Values<'ctx, B, C> {
        Params::values(&ValidatedFunctionParams::new(self.function))
    }
}

/// Variadic twin of [`TypedFunctionValue`]: wraps a raw function whose
/// signature is `(Params..., ...)` — the fixed-prefix parameters are
/// statically typed via `Params`, and the `...` tail is accepted at
/// each call site through [`crate::IrBuilder::varargs_call`]'s
/// erased trailing argument list. Mirrors LLVM's variadic-function
/// convention (`FunctionType::isVarArg`); the fixed-arity
/// [`TypedFunctionValue`] and this facade are mutually exclusive —
/// each requires the opposite of [`crate::derived_types::FunctionType::is_var_arg`]
/// at construction time. `C` is the handle's [`Capability`] (D8), the
/// capability of the function it wraps.
pub struct TypedVarArgsFunctionValue<'ctx, Ret, Params, B: ModuleBrand, C: Capability = Mutable>
where
    Ret: FunctionReturn,
    Params: FunctionParamList,
{
    function: FunctionValue<'ctx, Ret::Marker, B, C>,
    _ret: PhantomData<Ret>,
    _params: PhantomData<Params>,
}

impl<'ctx, Ret, Params, B, C> Clone for TypedVarArgsFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<'ctx, Ret, Params, B, C> Copy for TypedVarArgsFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
}

impl<'ctx, Ret, Params, B, C> PartialEq for TypedVarArgsFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.function == other.function
    }
}

impl<'ctx, Ret, Params, B, C> Eq for TypedVarArgsFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
}

impl<'ctx, Ret, Params, B, C> Hash for TypedVarArgsFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.function.hash(state);
    }
}

impl<'ctx, Ret, Params, B, C> fmt::Debug for TypedVarArgsFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TypedVarArgsFunctionValue")
            .field("function", &self.function)
            .finish()
    }
}

impl<Ret, Params, B, C> CapabilityOf for TypedVarArgsFunctionValue<'_, Ret, Params, B, C>
where
    B: ModuleBrand,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    type Capability = C;
}

impl<'ctx, Ret, Params, B, C> TypedVarArgsFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand + 'ctx,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    /// Wrap an existing raw function after validating the fixed-prefix
    /// schema and the variadic marker. The facade keeps the function's
    /// capability.
    /// Re-admit a retained handle before invoking any schema callbacks.
    pub fn try_from_function(function: FunctionValue<'ctx, Ret::Marker, B, C>) -> IrResult<Self> {
        function.as_erased().live_data()?;
        Self::try_from_live_function(function)
    }

    /// The caller just admitted the function or resolved its ID.
    pub(super) fn try_from_live_function(
        function: FunctionValue<'ctx, Ret::Marker, B, C>,
    ) -> IrResult<Self> {
        if !function.signature().is_var_arg() {
            return Err(IrError::MissingVarArgsSignature);
        }
        check_schema::<Ret, Params, _>(function.signature())?;
        Self::from_checked_signature(function)
    }

    /// The caller checked the signature, including the variadic flag.
    /// These hooks need an actual function and can still refuse a typed view.
    pub(super) fn from_checked_signature(
        function: FunctionValue<'ctx, Ret::Marker, B, C>,
    ) -> IrResult<Self> {
        let return_type = function.return_type();
        Params::validate(function.read_only())?;
        // A downstream schema callback can interrupt this owner. Check
        // again before retaining types and issuing new evidence.
        function.module.module().require_coherent()?;
        // As in `TypedFunctionValue::try_from_function`.
        Ret::hold_ir_type(return_type, CrateOnly(()));
        Params::hold(function.read_only(), CrateOnly(()))?;
        Ok(Self {
            function,
            _ret: PhantomData,
            _params: PhantomData,
        })
    }

    /// Storable, module-tagged [`TypedVarArgsFunctionId<Ret, Params>`] for
    /// this function (0.0.4), resolvable via
    /// [`Module::resolve`](crate::Module::resolve) /
    /// [`Module::try_view`](crate::Module::try_view).
    #[inline]
    pub fn id(self) -> TypedVarArgsFunctionId<Ret, Params, B> {
        // Internal: the id takes the function's own module tag.
        TypedVarArgsFunctionId::from_raw(
            self.function.module.id(),
            self.function.slot_trusting_same_module(),
        )
    }

    /// Return the underlying return-typed function handle, at this facade's
    /// capability.
    #[inline]
    pub fn as_function(self) -> FunctionValue<'ctx, Ret::Marker, B, C> {
        self.function
    }

    /// Append a basic block to this function.
    #[inline]
    pub fn append_basic_block<Name>(
        self,
        layout: &mut LayoutToken<'ctx, B>,
        name: Name,
    ) -> IrResult<BasicBlock<'ctx, Ret::Marker, Unterminated, B>>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.function.append_basic_block(layout, name)
    }

    /// Construct a builder whose return typestate matches this function.
    #[inline]
    pub fn builder<'m>(
        self,
        key: &'m mut crate::LayoutToken<'ctx, B>,
    ) -> IrBuilder<'m, 'ctx, B, ConstantFolder, Unpositioned, Ret::Marker>
    where
        C: CanMutate,
    {
        IrBuilder::new_for::<Ret::Marker>(key)
    }
}

impl<'ctx, Ret, Params, B, C> TypedVarArgsFunctionValue<'ctx, Ret, Params, B, C>
where
    B: ModuleBrand + 'ctx,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    C: Capability,
{
    /// Return typed fixed-prefix parameter values in declaration order, at
    /// the facade's capability. The `...` tail is not represented here — it
    /// is supplied per-call through [`crate::IrBuilder::varargs_call`].
    #[inline]
    pub fn params(self) -> Params::Values<'ctx, B, C> {
        Params::values(&ValidatedFunctionParams::new(self.function))
    }
}

// --------------------------------------------------------------------------
// Typed callee operands
// --------------------------------------------------------------------------
//
// The schema-typed twins of [`IntoCallee`](crate::IntoCallee): one trait per
// callee facade, because the facade *is* the target handle and the builders'
// `Ret` / `Params` inference reads it straight off the impl. Same shape as
// every other operand trait here — module-taking, fallible, sealed, with
// explicit per-type impls rather than a blanket over `Sized` or a facade
// trait, which would collide with the concrete impls (Rust has no negative
// reasoning).

mod typed_callee_sealed {
    pub trait Sealed {}
}

/// Values accepted where a builder names a **schema-typed** direct callee —
/// the callee operand of [`call`](crate::IrBuilder::call),
/// [`invoke`](crate::IrBuilder::invoke) and their `_with_config` /
/// chainable twins.
///
/// The storable currency at these positions is [`TypedFunctionId`], which is
/// what [`Globals::add_typed_function`](crate::Globals::add_typed_function) and
/// [`FunctionValue::with_typed_signature`](crate::FunctionValue::with_typed_signature)
/// hand back; the borrowing [`TypedFunctionValue`] is accepted directly too.
/// Resolution is module-checked and fallible — a [`TypedFunctionId`] minted in
/// another module yields [`IrError::ForeignValueId`] — and re-validates the
/// full schema through the facade's own `try_from_function`, exactly as
/// [`Module::resolve`](crate::Module::resolve) does, so an id can never name a slot
/// whose signature has since stopped matching `Ret` / `Params`.
pub trait IntoTypedCallee<'ctx, Ret, Params, B>: typed_callee_sealed::Sealed
where
    Ret: FunctionReturn,
    Params: FunctionParamList,
    B: ModuleBrand,
{
    #[doc(hidden)]
    fn into_typed_callee(
        self,
        module: ModuleRef<'ctx, B>,
    ) -> IrResult<TypedFunctionValue<'ctx, Ret, Params, B>>;
}

/// The variadic twin of [`IntoTypedCallee`], accepted at
/// [`varargs_call`](crate::IrBuilder::varargs_call)'s callee
/// position. Separate from [`IntoTypedCallee`] because the two facades are
/// exactly what separates a fixed-arity declaration from a `...` one — a
/// single trait would let a non-variadic callee reach the varargs builder.
pub trait IntoVarArgsCallee<'ctx, Ret, Params, B>: typed_callee_sealed::Sealed
where
    Ret: FunctionReturn,
    Params: FunctionParamList,
    B: ModuleBrand,
{
    #[doc(hidden)]
    fn into_varargs_callee(
        self,
        module: ModuleRef<'ctx, B>,
    ) -> IrResult<TypedVarArgsFunctionValue<'ctx, Ret, Params, B>>;
}

/// Implement one typed-callee trait for its facade handle (infallible) and its
/// id (module-checked through [`ViewIn`](crate::value_id::ViewIn), the same
/// resolver [`Module::resolve`](crate::Module::resolve) uses).
macro_rules! impl_into_typed_callee {
    ($trait:ident :: $method:ident => $facade:ident, $id:ident) => {
        impl<'ctx, Ret, Params, B, C> typed_callee_sealed::Sealed
            for $facade<'ctx, Ret, Params, B, C>
        where
            Ret: FunctionReturn,
            Params: FunctionParamList,
            B: ModuleBrand,
            C: Capability,
        {
        }

        impl<'ctx, Ret, Params, B, C> $trait<'ctx, Ret, Params, B>
            for $facade<'ctx, Ret, Params, B, C>
        where
            Ret: FunctionReturn,
            Params: FunctionParamList,
            B: ModuleBrand + 'ctx,
            C: Capability,
        {
            #[inline]
            fn $method(
                self,
                module: ModuleRef<'ctx, B>,
            ) -> IrResult<$facade<'ctx, Ret, Params, B>> {
                // Boundary: refuse a facade whose function another module
                // minted. A facade of any capability is admitted and its
                // function re-minted at `module`'s; the schema it was
                // validated against rides along unchanged.
                let function = IntoCallee::into_callee(self.as_function(), module)?;
                Ok($facade {
                    function,
                    _ret: PhantomData,
                    _params: PhantomData,
                })
            }
        }

        impl<Ret, Params, B> typed_callee_sealed::Sealed for $id<Ret, Params, B>
        where
            Ret: FunctionReturn,
            Params: FunctionParamList,
            B: ModuleBrand,
        {
        }

        impl<'ctx, Ret, Params, B> $trait<'ctx, Ret, Params, B> for $id<Ret, Params, B>
        where
            Ret: FunctionReturn,
            Params: FunctionParamList,
            B: ModuleBrand + 'ctx,
        {
            #[inline]
            fn $method(
                self,
                module: ModuleRef<'ctx, B>,
            ) -> IrResult<$facade<'ctx, Ret, Params, B>> {
                self.resolve_checked(module)
            }
        }
    };
}

impl_into_typed_callee!(
    IntoTypedCallee::into_typed_callee => TypedFunctionValue, TypedFunctionId
);
impl_into_typed_callee!(
    IntoVarArgsCallee::into_varargs_callee => TypedVarArgsFunctionValue, TypedVarArgsFunctionId
);

impl FunctionReturn for () {
    type Marker = ();

    #[inline]
    fn ir_type<'ctx, B>(
        module: &mut SignatureTypes<'_, 'ctx, B>,
    ) -> IrResult<Type<'ctx, B, ReadOnly>>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(module.as_view().void_type().as_type())
    }

    #[inline]
    fn matches_ir_type<'ctx, B, C: Capability>(ty: Type<'ctx, B, C>) -> bool
    where
        B: ModuleBrand + 'ctx,
    {
        matches!(ty.kind(), TypeKind::Void)
    }

    #[inline]
    fn expected_kind_label() -> TypeKindLabel {
        TypeKindLabel::Void
    }

    type CallResult<'ctx, B: ModuleBrand + 'ctx, C: Capability> = ();

    #[inline]
    fn call_result_from_value<'ctx, B, C: Capability>(
        validated: &token::ValidatedCallResult<Self, Value<'ctx, B, C>>,
    ) -> Self::CallResult<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        let _ = validated;
    }
}

impl<const AS: u32> FunctionReturn for Ptr<AS> {
    type Marker = Ptr<AS>;

    #[inline]
    fn ir_type<'ctx, B>(
        module: &mut SignatureTypes<'_, 'ctx, B>,
    ) -> IrResult<Type<'ctx, B, ReadOnly>>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(module.as_view().ptr_type_in::<AS>().as_type())
    }

    /// A pointer in address space `AS` exactly.
    #[inline]
    fn matches_ir_type<'ctx, B, C: Capability>(ty: Type<'ctx, B, C>) -> bool
    where
        B: ModuleBrand + 'ctx,
    {
        PointerType::<Space<AS>, B, C>::try_from(ty).is_ok()
    }

    #[inline]
    fn expected_kind_label() -> TypeKindLabel {
        TypeKindLabel::Pointer
    }

    type CallResult<'ctx, B: ModuleBrand + 'ctx, C: Capability> =
        PointerValue<'ctx, Space<AS>, B, C>;

    #[inline]
    fn call_result_from_value<'ctx, B, C: Capability>(
        value: &token::ValidatedCallResult<Self, Value<'ctx, B, C>>,
    ) -> Self::CallResult<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        PointerValue::from_value_unchecked(value.input())
    }
}

// The scalar type is already available from the reader. Use the
// same constructor for materialization and for CallInst::init's check.
macro_rules! scalar_parameter_type {
    ($method:ident $(::<$number:ident>)?) => {
        #[inline]
        fn ir_type<'ctx, B>(
            module: &mut SignatureTypes<'_, 'ctx, B>,
        ) -> IrResult<Type<'ctx, B, ReadOnly>>
        where
            B: ModuleBrand + 'ctx,
        {
            Ok(module.as_view().$method$(::<$number>)?().as_type())
        }

        #[inline]
        fn plan_mint<'ctx, B>(
            module: ModuleRef<'ctx, B, ReadOnly>,
            _plan: &mut MintPlan,
            argument: Option<(usize, Type<'ctx, B, ReadOnly>)>,
            _token: CrateOnly,
        ) -> IrResult<()>
        where
            B: ModuleBrand + 'ctx,
        {
            if let Some((index, got)) = argument {
                let expected = module.as_view().$method$(::<$number>)?().as_type();
                if got != expected {
                    return Err(IrError::CallArgumentTypeMismatch {
                        index,
                        expected: expected.to_string(),
                        got: got.to_string(),
                    });
                }
            }
            Ok(())
        }
    };
}

impl<const AS: u32> FunctionParam for Ptr<AS> {
    type Value<'ctx, B: ModuleBrand + 'ctx, C: Capability> = PointerValue<'ctx, Space<AS>, B, C>;

    scalar_parameter_type!(ptr_type_in::<AS>);

    #[inline]
    fn validate_argument<'ctx, B>(arg: Argument<'ctx, B, ReadOnly>) -> IrResult<()>
    where
        B: ModuleBrand + 'ctx,
    {
        PointerValue::<Space<AS>, B, ReadOnly>::try_from(arg).map(|_| ())
    }

    #[inline]
    fn value_from_argument<'ctx, B, C: Capability>(
        arg: &ValidatedFunctionParams<Self, Argument<'ctx, B, C>>,
    ) -> Self::Value<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        PointerValue::from_value_unchecked(arg.input().as_erased())
    }

    #[inline]
    fn value_from_value<'ctx, B, C: Capability>(
        value: &ValidatedFunctionParams<Self, Value<'ctx, B, C>>,
    ) -> Self::Value<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        PointerValue::from_value_unchecked(value.input())
    }
}

macro_rules! impl_int_signature_marker {
    ($marker:ty, $method:ident, $bits:literal) => {
        impl FunctionReturn for $marker {
            type Marker = $marker;

            #[inline]
            fn ir_type<'ctx, B>(module: &mut SignatureTypes<'_, 'ctx, B>) -> IrResult<Type<'ctx, B, ReadOnly>>
            where
                B: ModuleBrand + 'ctx,
            {
                Ok(module.as_view().$method().as_type())
            }

            #[inline]
            fn matches_ir_type<'ctx, B, C: Capability>(ty: Type<'ctx, B, C>) -> bool
            where
                B: ModuleBrand + 'ctx,
            {
                matches!(ty.kind(), TypeKind::Integer { bits } if bits == $bits)
            }

            #[inline]
            fn expected_kind_label() -> TypeKindLabel {
                TypeKindLabel::Integer
            }

            type CallResult<'ctx, B: ModuleBrand + 'ctx, C: Capability> = IntValue<'ctx, $marker, B, C>;

            #[inline]
            fn call_result_from_value<'ctx, B, C: Capability>(
                value: &token::ValidatedCallResult<Self, Value<'ctx, B, C>>,
            ) -> Self::CallResult<'ctx, B, C>
            where
                B: ModuleBrand + 'ctx,
            {
                IntValue::<$marker, B, C>::from_value_unchecked(value.input())
            }
        }

        impl FunctionParam for $marker {
            type Value<'ctx, B: ModuleBrand + 'ctx, C: Capability> = IntValue<'ctx, $marker, B, C>;

            scalar_parameter_type!($method);

            #[inline]
            fn validate_argument<'ctx, B>(arg: Argument<'ctx, B, ReadOnly>) -> IrResult<()>
            where
                B: ModuleBrand + 'ctx,
            {
                IntValue::<$marker, B, ReadOnly>::try_from(arg).map(|_| ())
            }

            #[inline]
            fn value_from_argument<'ctx, B, C: Capability>(
                arg: &ValidatedFunctionParams<Self, Argument<'ctx, B, C>>,
            ) -> Self::Value<'ctx, B, C>
            where
                B: ModuleBrand + 'ctx,
            {
                IntValue::<$marker, B, C>::from_value_unchecked(arg.input().as_erased())
            }

            #[inline]
            fn value_from_value<'ctx, B, C: Capability>(
                value: &ValidatedFunctionParams<Self, Value<'ctx, B, C>>,
            ) -> Self::Value<'ctx, B, C>
            where
                B: ModuleBrand + 'ctx,
            {
                IntValue::<$marker, B, C>::from_value_unchecked(value.input())
            }
        }
    };
}

impl_int_signature_marker!(bool, bool_type, 1);
impl_int_signature_marker!(i8, i8_type, 8);
impl_int_signature_marker!(i16, i16_type, 16);
impl_int_signature_marker!(i32, i32_type, 32);
impl_int_signature_marker!(i64, i64_type, 64);
impl_int_signature_marker!(i128, i128_type, 128);

impl<const N: u32> FunctionReturn for Width<N> {
    type Marker = Width<N>;

    #[inline]
    fn ir_type<'ctx, B>(
        module: &mut SignatureTypes<'_, 'ctx, B>,
    ) -> IrResult<Type<'ctx, B, ReadOnly>>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(module.as_view().int_type_n::<N>().as_type())
    }

    #[inline]
    fn matches_ir_type<'ctx, B, C: Capability>(ty: Type<'ctx, B, C>) -> bool
    where
        B: ModuleBrand + 'ctx,
    {
        matches!(ty.kind(), TypeKind::Integer { bits } if bits == N)
    }

    #[inline]
    fn expected_kind_label() -> TypeKindLabel {
        TypeKindLabel::Integer
    }

    type CallResult<'ctx, B: ModuleBrand + 'ctx, C: Capability> = IntValue<'ctx, Width<N>, B, C>;

    #[inline]
    fn call_result_from_value<'ctx, B, C: Capability>(
        value: &token::ValidatedCallResult<Self, Value<'ctx, B, C>>,
    ) -> Self::CallResult<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        IntValue::<Width<N>, B, C>::from_value_unchecked(value.input())
    }
}

impl<const N: u32> FunctionParam for Width<N> {
    type Value<'ctx, B: ModuleBrand + 'ctx, C: Capability> = IntValue<'ctx, Width<N>, B, C>;

    scalar_parameter_type!(int_type_n::<N>);

    #[inline]
    fn validate_argument<'ctx, B>(arg: Argument<'ctx, B, ReadOnly>) -> IrResult<()>
    where
        B: ModuleBrand + 'ctx,
    {
        IntValue::<Width<N>, B, ReadOnly>::try_from(arg).map(|_| ())
    }

    #[inline]
    fn value_from_argument<'ctx, B, C: Capability>(
        arg: &ValidatedFunctionParams<Self, Argument<'ctx, B, C>>,
    ) -> Self::Value<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        IntValue::<Width<N>, B, C>::from_value_unchecked(arg.input().as_erased())
    }

    #[inline]
    fn value_from_value<'ctx, B, C: Capability>(
        value: &ValidatedFunctionParams<Self, Value<'ctx, B, C>>,
    ) -> Self::Value<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        IntValue::<Width<N>, B, C>::from_value_unchecked(value.input())
    }
}

macro_rules! impl_float_signature_marker {
    ($marker:ty, $method:ident, $kind:pat, $label:ident) => {
        impl FunctionReturn for $marker {
            type Marker = $marker;

            #[inline]
            fn ir_type<'ctx, B>(
                module: &mut SignatureTypes<'_, 'ctx, B>,
            ) -> IrResult<Type<'ctx, B, ReadOnly>>
            where
                B: ModuleBrand + 'ctx,
            {
                Ok(module.as_view().$method().as_type())
            }

            #[inline]
            fn matches_ir_type<'ctx, B, C: Capability>(ty: Type<'ctx, B, C>) -> bool
            where
                B: ModuleBrand + 'ctx,
            {
                matches!(ty.kind(), $kind)
            }

            #[inline]
            fn expected_kind_label() -> TypeKindLabel {
                TypeKindLabel::$label
            }

            type CallResult<'ctx, B: ModuleBrand + 'ctx, C: Capability> =
                FloatValue<'ctx, $marker, B, C>;

            #[inline]
            fn call_result_from_value<'ctx, B, C: Capability>(
                value: &token::ValidatedCallResult<Self, Value<'ctx, B, C>>,
            ) -> Self::CallResult<'ctx, B, C>
            where
                B: ModuleBrand + 'ctx,
            {
                FloatValue::<$marker, B, C>::from_value_unchecked(value.input())
            }
        }

        impl FunctionParam for $marker {
            type Value<'ctx, B: ModuleBrand + 'ctx, C: Capability> =
                FloatValue<'ctx, $marker, B, C>;

            scalar_parameter_type!($method);

            #[inline]
            fn validate_argument<'ctx, B>(arg: Argument<'ctx, B, ReadOnly>) -> IrResult<()>
            where
                B: ModuleBrand + 'ctx,
            {
                FloatValue::<$marker, B, ReadOnly>::try_from(arg).map(|_| ())
            }

            #[inline]
            fn value_from_argument<'ctx, B, C: Capability>(
                arg: &ValidatedFunctionParams<Self, Argument<'ctx, B, C>>,
            ) -> Self::Value<'ctx, B, C>
            where
                B: ModuleBrand + 'ctx,
            {
                FloatValue::<$marker, B, C>::from_value_unchecked(arg.input().as_erased())
            }

            #[inline]
            fn value_from_value<'ctx, B, C: Capability>(
                value: &ValidatedFunctionParams<Self, Value<'ctx, B, C>>,
            ) -> Self::Value<'ctx, B, C>
            where
                B: ModuleBrand + 'ctx,
            {
                FloatValue::<$marker, B, C>::from_value_unchecked(value.input())
            }
        }
    };
}

impl_float_signature_marker!(f32, f32_type, TypeKind::Float, Float);
impl_float_signature_marker!(f64, f64_type, TypeKind::Double, Double);
impl_float_signature_marker!(Half, half_type, TypeKind::Half, Half);
impl_float_signature_marker!(Bfloat, bfloat_type, TypeKind::Bfloat, Bfloat);
impl_float_signature_marker!(Fp128, fp128_type, TypeKind::Fp128, Fp128);
impl_float_signature_marker!(X86Fp80, x86_fp80_type, TypeKind::X86Fp80, X86Fp80);
impl_float_signature_marker!(PpcFp128, ppc_fp128_type, TypeKind::PpcFp128, PpcFp128);

fn next_function_param<'ctx, B, C, I>(params: &mut I) -> Argument<'ctx, B, C>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    I: Iterator<Item = Argument<'ctx, B, C>>,
{
    match params.next() {
        Some(arg) => arg,
        None => unreachable!(
            "TypedFunctionValue invariant: parameter tuple arity matches function signature"
        ),
    }
}

impl FunctionParamList for () {
    const ARITY: u32 = 0;
    type Values<'ctx, B: ModuleBrand + 'ctx, C: Capability> = ();

    #[inline]
    fn ir_types<'ctx, B>(
        _module: &mut SignatureTypes<'_, 'ctx, B>,
    ) -> IrResult<Vec<Type<'ctx, B, ReadOnly>>>
    where
        B: ModuleBrand + 'ctx,
    {
        Ok(Vec::new())
    }

    #[inline]
    fn validate<'ctx, R, B>(_function: FunctionValue<'ctx, R, B, ReadOnly>) -> IrResult<()>
    where
        R: ReturnMarker,
        B: ModuleBrand + 'ctx,
    {
        Ok(())
    }

    #[inline]
    fn values<'ctx, R, B, C: Capability>(
        _validated: &ValidatedFunctionParams<Self, FunctionValue<'ctx, R, B, C>>,
    ) -> Self::Values<'ctx, B, C>
    where
        R: ReturnMarker,
        B: ModuleBrand + 'ctx,
    {
    }

    #[inline]
    fn values_from_phi_values<'ctx, B, C: Capability>(
        _validated: &ValidatedFunctionParams<Self, &[Value<'ctx, B, C>]>,
    ) -> Self::Values<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
    }
}

macro_rules! impl_param_list_tuple {
    ($arity:literal; $($param:ident: $slot:literal),+) => {
        impl<$($param: FunctionParam),+> BlockParamsSeal for ($($param,)+) {
            const TYPED_ARITY: Option<u8> = Some($arity);
        }

        impl<$($param),+> FunctionParamList for ($($param,)+)
        where
            $($param: FunctionParam,)+
        {
            const ARITY: u32 = $arity;
            type Values<'ctx, B: ModuleBrand + 'ctx, C: Capability> = ($($param::Value<'ctx, B, C>,)+);

            #[inline]
            fn ir_types<'ctx, B>(module: &mut SignatureTypes<'_, 'ctx, B>) -> IrResult<Vec<Type<'ctx, B, ReadOnly>>>
            where
                B: ModuleBrand + 'ctx,
            {
                Ok(vec![$($param::ir_type(module)?),+])
            }

            #[inline]
            fn plan_mints<'ctx, B>(
                module: ModuleRef<'ctx, B, ReadOnly>,
                plan: &mut MintPlan,
                arguments: Option<&LoweredCallArguments>,
                token: CrateOnly,
            ) -> IrResult<()>
            where
                B: ModuleBrand + 'ctx,
            {
                $(
                    let argument = arguments.map(|arguments| {
                        // The sealed lowering has exactly one admitted slot per parameter.
                        let slot = arguments.slots[$slot];
                        ($slot, Type::new(module.context().value_data(slot).ty, module))
                    });
                    $param::plan_mint(module, plan, argument, token)?;
                )+
                Ok(())
            }

            #[inline]
            fn validate<'ctx, R, B>(function: FunctionValue<'ctx, R, B, ReadOnly>) -> IrResult<()>
            where
                R: ReturnMarker,
                B: ModuleBrand + 'ctx,
            {
                $(
                    $param::validate_argument(function.param($slot)?)?;
                )+
                Ok(())
            }

            #[inline]
            fn hold<'ctx, R, B>(
                function: FunctionValue<'ctx, R, B, ReadOnly>,
                token: CrateOnly,
            ) -> IrResult<()>
            where
                R: ReturnMarker,
                B: ModuleBrand + 'ctx,
            {
                $($param::hold_argument(function.param($slot)?, token);)+
                Ok(())
            }

            #[inline]
            fn values<'ctx, R, B, C: Capability>(
                function: &ValidatedFunctionParams<Self, FunctionValue<'ctx, R, B, C>>,
            ) -> Self::Values<'ctx, B, C>
            where
                R: ReturnMarker,
                B: ModuleBrand + 'ctx,
            {
                let mut params = function.input().params();
                ($($param::value_from_argument(&ValidatedFunctionParams::new(next_function_param(&mut params))),)+)
            }

            #[inline]
            fn values_from_phi_values<'ctx, B, C: Capability>(
                phi_values: &ValidatedFunctionParams<Self, &[Value<'ctx, B, C>]>,
            ) -> Self::Values<'ctx, B, C>
            where
                B: ModuleBrand + 'ctx,
            {
                // `append_block_typed` builds exactly one head-phi per
                // `ir_types` entry (arity `$arity`) in order, so `$slot` is
                // always in bounds and names the phi for position `$slot`.
                ($($param::value_from_value(&ValidatedFunctionParams::new(phi_values.input()[$slot])),)+)
            }
        }
    };
}

impl_param_list_tuple!(1; A0: 0);
impl_param_list_tuple!(2; A0: 0, A1: 1);
impl_param_list_tuple!(3; A0: 0, A1: 1, A2: 2);
impl_param_list_tuple!(4; A0: 0, A1: 1, A2: 2, A3: 3);
impl_param_list_tuple!(5; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4);
impl_param_list_tuple!(6; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5);
impl_param_list_tuple!(7; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6);
impl_param_list_tuple!(8; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6, A7: 7);
impl_param_list_tuple!(9; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6, A7: 7, A8: 8);
impl_param_list_tuple!(10; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6, A7: 7, A8: 8, A9: 9);
impl_param_list_tuple!(11; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6, A7: 7, A8: 8, A9: 9, A10: 10);
impl_param_list_tuple!(12; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6, A7: 7, A8: 8, A9: 9, A10: 10, A11: 11);
impl_param_list_tuple!(13; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6, A7: 7, A8: 8, A9: 9, A10: 10, A11: 11, A12: 12);
impl_param_list_tuple!(14; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6, A7: 7, A8: 8, A9: 9, A10: 10, A11: 11, A12: 12, A13: 13);
impl_param_list_tuple!(15; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6, A7: 7, A8: 8, A9: 9, A10: 10, A11: 11, A12: 12, A13: 13, A14: 14);
impl_param_list_tuple!(16; A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5, A6: 6, A7: 7, A8: 8, A9: 9, A10: 10, A11: 11, A12: 12, A13: 13, A14: 14, A15: 15);

macro_rules! impl_function_signature {
    ($($param:ident),* $(,)?) => {
        impl<Ret, $($param,)*> FunctionSignature for fn($($param),*) -> Ret
        where
            Ret: FunctionReturn,
            ($($param,)*): FunctionParamList,
        {
            type Ret = Ret;
            type Params = ($($param,)*);
        }

        impl<Ret, $($param,)*> FunctionSignature for unsafe fn($($param),*) -> Ret
        where
            Ret: FunctionReturn,
            ($($param,)*): FunctionParamList,
        {
            type Ret = Ret;
            type Params = ($($param,)*);
        }

        impl<Ret, $($param,)*> FunctionSignature for extern "C" fn($($param),*) -> Ret
        where
            Ret: FunctionReturn,
            ($($param,)*): FunctionParamList,
        {
            type Ret = Ret;
            type Params = ($($param,)*);
        }

        impl<Ret, $($param,)*> FunctionSignature for unsafe extern "C" fn($($param),*) -> Ret
        where
            Ret: FunctionReturn,
            ($($param,)*): FunctionParamList,
        {
            type Ret = Ret;
            type Params = ($($param,)*);
        }

        impl<Ret, $($param,)*> FunctionSignature for extern "system" fn($($param),*) -> Ret
        where
            Ret: FunctionReturn,
            ($($param,)*): FunctionParamList,
        {
            type Ret = Ret;
            type Params = ($($param,)*);
        }

        impl<Ret, $($param,)*> FunctionSignature for unsafe extern "system" fn($($param),*) -> Ret
        where
            Ret: FunctionReturn,
            ($($param,)*): FunctionParamList,
        {
            type Ret = Ret;
            type Params = ($($param,)*);
        }
    };
}

impl_function_signature!();
impl_function_signature!(A0);
impl_function_signature!(A0, A1);
impl_function_signature!(A0, A1, A2);
impl_function_signature!(A0, A1, A2, A3);
impl_function_signature!(A0, A1, A2, A3, A4);
impl_function_signature!(A0, A1, A2, A3, A4, A5);
impl_function_signature!(A0, A1, A2, A3, A4, A5, A6);
impl_function_signature!(A0, A1, A2, A3, A4, A5, A6, A7);
impl_function_signature!(A0, A1, A2, A3, A4, A5, A6, A7, A8);
impl_function_signature!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9);
impl_function_signature!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10);
impl_function_signature!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11);
impl_function_signature!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12);
impl_function_signature!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13);
impl_function_signature!(
    A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13, A14
);
impl_function_signature!(
    A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13, A14, A15
);

/// Inputs that can fill the call-argument slot described by schema
/// token `P` in a typed call. Mirrors the multi-source posture of
/// [`IntoIrField`](crate::IntoIrField): typed handles, their storable
/// ids, constants, and Rust literals all lift through the underlying
/// operand traits. Cross-module rejection lives inside those traits'
/// `into_*_value(module)` methods (D7), not at the call site.
///
/// An **erased** `Value` does *not* lift here. The no-silent-erasure cut
/// removed those impls: widening a typed argument to `Value` at a typed
/// call site would discard exactly the width/kind the schema exists to
/// check. Spell the narrowing (`TryFrom`) if you are starting from an
/// erased handle, or use the `_dyn` call builders, which take erased
/// arguments by design and check them at build time.
///
/// ## Diagnostic behavior
///
/// The `#[diagnostic::on_unimplemented]` message below only fires when a
/// call-argument type has **zero** candidate `IntoCallArg<P>` impls at
/// all -- the case for schema types with no matching family (e.g. a
/// struct-schema slot fed a type with no `IntoCallArg` impl in scope, or
/// an unrelated concrete type like `String`). For the int / float /
/// pointer slot families, `IntoCallArg` is implemented through a blanket
/// impl bounded by the underlying lift trait (`IntoIntValue<W>` /
/// `IntoFloatValue<K>` / `IntoPointerValue`); when the argument fails to
/// satisfy that lift-trait bound, rustc reports the *lift trait* as
/// unsatisfied, not `IntoCallArg` itself, so this message is not shown --
/// the caller instead sees the root `IntoIntValue<W>` (or float/pointer
/// equivalent) trait-bound error. Both shapes are locked by compile-fail
/// fixtures: `tests/compile_fail/typed_call_wrong_arg_type.rs` (no
/// candidate impl -- this message fires) and
/// `tests/compile_fail/typed_call_wrong_arg_type_lifted.rs` (candidate
/// impl exists, root lift-trait bound fails instead).
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot fill a call-argument slot of schema `{P}`",
    label = "wrong argument type for this parameter position"
)]
pub trait IntoCallArg<'ctx, P: FunctionParam, B: ModuleBrand>: Sized {
    /// An operand accepted by the sealed lift for `P`. An erased operand
    /// can be supplied as [`CheckedCallArg`] for a runtime type check.
    type Operand: call_arg::Lift<'ctx, P, B>;

    fn into_call_operand(self) -> Self::Operand;
}

mod call_arg {
    use super::{FunctionParam, IrResult, ModuleBrand, ModuleRef, Value};

    pub trait Lift<'ctx, P: FunctionParam, B: ModuleBrand>: Sized {
        const NEEDS_TYPE_CHECK: bool = false;

        fn into_call_arg(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>>;
    }
}

pub(crate) use call_arg::Lift as CallArgLift;

/// Project an erased value from a custom [`IntoCallArg`] implementation.
/// The call site admits its owner and liveness and checks its exact IR type
/// against the callee. Typed operand projections skip this dynamic check.
#[derive(Debug)]
pub struct CheckedCallArg<'ctx, B: ModuleBrand, C: Capability = Mutable>(pub Value<'ctx, B, C>);

impl<'ctx, P: FunctionParam, B: ModuleBrand + 'ctx, C: Capability> CallArgLift<'ctx, P, B>
    for CheckedCallArg<'ctx, B, C>
{
    const NEEDS_TYPE_CHECK: bool = true;

    fn into_call_arg(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
        self.0.admitted_at(module)
    }
}

macro_rules! impl_call_lift {
    ($p:ty, $bound:path, $method:ident $(, const $n:ident: u32)?) => {
        impl<'ctx, B: ModuleBrand + 'ctx, V: $bound $(, const $n: u32)?>
            IntoCallArg<'ctx, $p, B> for V
        {
            type Operand = Self;

            #[inline]
            fn into_call_operand(self) -> Self { self }
        }

        impl<'ctx, B: ModuleBrand + 'ctx, V: $bound $(, const $n: u32)?>
            CallArgLift<'ctx, $p, B> for V
        {
            #[inline]
            fn into_call_arg(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
                Ok(self.$method(module)?.as_erased())
            }
        }
    };
}

macro_rules! impl_into_call_arg_int {
    ($($w:ty),+ $(,)?) => {$(
        impl_call_lift!($w, IntoIntValue<'ctx, $w, B>, into_int_value);
    )+};
}
impl_into_call_arg_int!(bool, i8, i16, i32, i64, i128);
impl_call_lift!(Width<N>, IntoIntValue<'ctx, Width<N>, B>, into_int_value, const N: u32);

macro_rules! impl_into_call_arg_float {
    ($($k:ty),+ $(,)?) => {$(
        impl_call_lift!($k, IntoFloatValue<'ctx, $k, B>, into_float_value);
    )+};
}
impl_into_call_arg_float!(f32, f64, Half, Bfloat, Fp128, X86Fp80, PpcFp128);
impl_call_lift!(Ptr<AS>, IntoPointerValue<'ctx, B, Space = Space<AS>>, into_pointer_value, const AS: u32);

mod call_args_sealed {
    pub trait Sealed {}

    /// The operand list `CallArgs::lower` produces:
    /// each argument's arena slot, admitted by its lift. The method takes the
    /// crate-only token, so no caller outside llvmkit can obtain one; the
    /// declaring module is private and the slots are crate-private all the
    /// same.
    #[derive(Debug)]
    pub struct LoweredCallArguments {
        pub(crate) slots: Box<[crate::value::ValueSlot]>,
        pub(crate) check_types: bool,
    }

    impl LoweredCallArguments {
        /// The number of lowered arguments.
        pub fn len(&self) -> usize {
            self.slots.len()
        }

        /// Whether no argument was lowered.
        pub fn is_empty(&self) -> bool {
            self.slots.is_empty()
        }
    }
}

pub(crate) use call_args_sealed::LoweredCallArguments;

/// Only the sealed tuple lowerings construct this list. Each has far fewer
/// than 2^27 - 1 arguments, independently of any downstream parameter
/// schema's claimed arity. Varargs and bundles need separate admission.
pub(crate) struct FixedCallArguments(Box<[crate::value::ValueSlot]>);

impl FixedCallArguments {
    pub(crate) fn into_slots(self) -> Box<[crate::value::ValueSlot]> {
        self.0
    }
}

impl LoweredCallArguments {
    /// Sealed typed projections have already established the exact argument
    /// types. Only a tuple containing a `CheckedCallArg` needs the callee's
    /// actual signature, including for custom parameter schemas.
    #[inline]
    pub(crate) fn for_call<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        self,
        module: &'ctx crate::module::ModuleCore,
        signature: impl FnOnce() -> crate::FunctionType<'ctx, B, C>,
    ) -> IrResult<FixedCallArguments> {
        if self.check_types {
            crate::ir_builder::validate_call_site_args(module, signature(), &self.slots)?;
        }
        Ok(FixedCallArguments(self.slots))
    }
}

/// Argument tuple for a typed call site: arity must equal
/// `Params::ARITY` and position `i` must satisfy `IntoCallArg<P_i>`.
/// Wrong arity has no impl (compile error); a wrong-typed position
/// fails its `IntoCallArg` bound (compile error).
#[diagnostic::on_unimplemented(
    message = "argument tuple `{Self}` does not match the callee's parameter schema `{Params}`",
    note = "argument count and per-position types must match the callee's typed signature"
)]
pub trait CallArgs<'ctx, Params: FunctionParamList, B: ModuleBrand>:
    Sized + call_args_sealed::Sealed
{
    /// Crate-internal: lower the tuple to the call's operand list, each
    /// argument admitted against `module` by its lift. The trait is public, so
    /// the method would be callable wherever the trait is in scope — and it
    /// interns constants into `module`, any module's, a `Verified` one
    /// included through `(&module).into()`. The [`CrateOnly`] argument is the
    /// lock: nothing outside llvmkit can build one.
    #[doc(hidden)]
    fn lower(self, module: ModuleRef<'ctx, B>, _: CrateOnly) -> IrResult<LoweredCallArguments>;
}

impl call_args_sealed::Sealed for () {}
impl<'ctx, B: ModuleBrand + 'ctx> CallArgs<'ctx, (), B> for () {
    #[inline]
    fn lower(self, _module: ModuleRef<'ctx, B>, _: CrateOnly) -> IrResult<LoweredCallArguments> {
        Ok(LoweredCallArguments {
            slots: Box::new([]),
            check_types: false,
        })
    }
}

macro_rules! impl_call_args_tuple {
    ($($p:ident / $v:ident / $x:ident),+) => {
        impl<$($v),+> call_args_sealed::Sealed for ($($v,)+) {}

        impl<'ctx, B, $($p,)+ $($v,)+> CallArgs<'ctx, ($($p,)+), B> for ($($v,)+)
        where
            B: ModuleBrand + 'ctx,
            $($p: FunctionParam,)+
            $($v: IntoCallArg<'ctx, $p, B>,)+
        {
            fn lower(
                self,
                module: ModuleRef<'ctx, B>,
                _: CrateOnly,
            ) -> IrResult<LoweredCallArguments> {
                let ($($x,)+) = self;
                // Resolve the projections through the crate's own lifts. Each
                // checks the owner and liveness against this module.
                let slots = Box::new([
                    $( <$v::Operand as CallArgLift<'ctx, $p, B>>::into_call_arg(
                        $x.into_call_operand(), module,
                    )?.slot_trusting_same_module(), )+
                ]);
                let check_types = $( <$v::Operand as CallArgLift<'ctx, $p, B>>::NEEDS_TYPE_CHECK )||+;
                Ok(LoweredCallArguments { slots, check_types })
            }
        }
    };
}
impl_call_args_tuple!(P0 / V0 / v0);
impl_call_args_tuple!(P0 / V0 / v0, P1 / V1 / v1);
impl_call_args_tuple!(P0 / V0 / v0, P1 / V1 / v1, P2 / V2 / v2);
impl_call_args_tuple!(P0 / V0 / v0, P1 / V1 / v1, P2 / V2 / v2, P3 / V3 / v3);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6,
    P7 / V7 / v7
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6,
    P7 / V7 / v7,
    P8 / V8 / v8
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6,
    P7 / V7 / v7,
    P8 / V8 / v8,
    P9 / V9 / v9
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6,
    P7 / V7 / v7,
    P8 / V8 / v8,
    P9 / V9 / v9,
    P10 / V10 / v10
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6,
    P7 / V7 / v7,
    P8 / V8 / v8,
    P9 / V9 / v9,
    P10 / V10 / v10,
    P11 / V11 / v11
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6,
    P7 / V7 / v7,
    P8 / V8 / v8,
    P9 / V9 / v9,
    P10 / V10 / v10,
    P11 / V11 / v11,
    P12 / V12 / v12
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6,
    P7 / V7 / v7,
    P8 / V8 / v8,
    P9 / V9 / v9,
    P10 / V10 / v10,
    P11 / V11 / v11,
    P12 / V12 / v12,
    P13 / V13 / v13
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6,
    P7 / V7 / v7,
    P8 / V8 / v8,
    P9 / V9 / v9,
    P10 / V10 / v10,
    P11 / V11 / v11,
    P12 / V12 / v12,
    P13 / V13 / v13,
    P14 / V14 / v14
);
impl_call_args_tuple!(
    P0 / V0 / v0,
    P1 / V1 / v1,
    P2 / V2 / v2,
    P3 / V3 / v3,
    P4 / V4 / v4,
    P5 / V5 / v5,
    P6 / V6 / v6,
    P7 / V7 / v7,
    P8 / V8 / v8,
    P9 / V9 / v9,
    P10 / V10 / v10,
    P11 / V11 / v11,
    P12 / V12 / v12,
    P13 / V13 / v13,
    P14 / V14 / v14,
    P15 / V15 / v15
);

#[cfg(test)]
mod tests {
    use crate::{CallArgs, CrateOnly, IrBuilder, IrError, Linkage};

    /// llvmkit-specific typed-call argument lowering; closest upstream coverage is
    /// `unittests/IR/InstructionsTest.cpp` for `CallInst` operand construction,
    /// since `CallArgs::lower` produces the operand list a typed call site passes
    /// to the underlying `CallInst` builder.
    ///
    /// In-crate since Task 24 fix round 2: `lower` takes the crate-only token,
    /// so it cannot be called from an integration test.
    #[test]
    fn call_args_lowers_tuple_to_value_ids() -> Result<(), IrError> {
        let mut module = crate::module_new!("call_args")?;
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i32, i32), _>("add", Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
        let (x, _rhs) = m.resolve(f)?.params();

        let ids =
            <(_, _) as CallArgs<'_, (i32, i32), _>>::lower((5_i32, x), m.into(), CrateOnly(()))?;

        assert!(
            !ids.check_types,
            "typed lifts have proven both parameter types"
        );
        assert_eq!(ids.len(), 2, "expected two lowered call-argument ids");
        b.ret(0_i32)?;
        Ok(())
    }
}
