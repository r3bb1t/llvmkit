use llvmkit::ir::{
    AddressSpace, Branded, CallInst, Callee, CallingConv, Dyn, FunctionValue, GlobalId, IrError,
    ModuleBrand, Ptr, ReadOnly, TypedFunctionId, Value,
};

use super::{Function, local_global};

pub(super) type Callback<B> = TypedFunctionId<Ptr, (Ptr,), B>;

#[derive(Branded)]
pub(super) struct Mutex<B: ModuleBrand>(GlobalId<B>);

pub(super) enum Call<B: ModuleBrand> {
    Create(Callback<B>),
    Join,
    Acquire(Mutex<B>),
    Release(Mutex<B>),
    Helper(Function<B>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CallGap {
    Indirect,
    SignatureMismatch,
    UnsupportedDeclaration,
    CallingConvention,
    OperandBundles,
    PassingAttributes,
    WorkerUnresolved,
    WorkerSignature,
    MutexAddress,
}

pub(super) enum CallDecodeError {
    Admission(IrError),
    Unmodeled(CallGap),
}

impl From<IrError> for CallDecodeError {
    fn from(error: IrError) -> Self {
        Self::Admission(error)
    }
}

impl From<CallGap> for CallDecodeError {
    fn from(gap: CallGap) -> Self {
        Self::Unmodeled(gap)
    }
}

impl<B: ModuleBrand> Call<B> {
    pub(super) fn decode(call: CallInst<'_, Dyn, B, ReadOnly>) -> Result<Self, CallDecodeError> {
        let function = match call.classify_callee() {
            Callee::Direct(function) => function,
            Callee::SignatureMismatch(_) => return Err(CallGap::SignatureMismatch.into()),
            Callee::Indirect(_) => return Err(CallGap::Indirect.into()),
        };
        if call.operand_bundles().len() != 0 {
            return Err(CallGap::OperandBundles.into());
        }
        if call.calling_conv() != function.calling_conv() {
            return Err(CallGap::CallingConvention.into());
        }
        if call.has_passing_attributes() || function.has_passing_attributes() {
            return Err(CallGap::PassingAttributes.into());
        }
        if function.entry_block()?.is_some() {
            return Ok(Self::Helper(function.id()));
        }
        if function.calling_conv() != CallingConv::C
            || function.address_space() != AddressSpace::DEFAULT
        {
            return Err(CallGap::UnsupportedDeclaration.into());
        }
        let Some(name) = function.name() else {
            return Err(CallGap::UnsupportedDeclaration.into());
        };
        let status = || {
            function
                .with_return_marker::<i32>()
                .map_err(|_| CallGap::SignatureMismatch)
        };
        let mut arguments = call.args();
        match name.as_str() {
            "pthread_create" => {
                status()?
                    .with_typed_params::<(Ptr, Ptr, Ptr, Ptr)>()
                    .map_err(|_| CallGap::SignatureMismatch)?;
                let target = arguments.nth(2).ok_or(CallGap::SignatureMismatch)?;
                let worker = FunctionValue::try_from(target.resolve_global_reference())
                    .map_err(|_| CallGap::WorkerUnresolved)?;
                if worker.has_passing_attributes()
                    || worker.calling_conv() != CallingConv::C
                    || worker.address_space() != AddressSpace::DEFAULT
                {
                    return Err(CallGap::WorkerSignature.into());
                }
                let callback = worker
                    .with_return_marker::<Ptr>()
                    .and_then(|function| function.with_typed_params::<(Ptr,)>())
                    .map_err(|_| CallGap::WorkerSignature)?;
                Ok(Self::Create(callback))
            }
            "pthread_join" => {
                // pthread_t is ABI-specific. These are the handle representations we model.
                let status = status()?;
                if status.with_typed_params::<(i64, Ptr)>().is_err()
                    && status.with_typed_params::<(i32, Ptr)>().is_err()
                    && status.with_typed_params::<(Ptr, Ptr)>().is_err()
                {
                    return Err(CallGap::SignatureMismatch.into());
                }
                Ok(Self::Join)
            }
            name @ ("pthread_mutex_lock" | "pthread_mutex_unlock") => {
                status()?
                    .with_typed_params::<(Ptr,)>()
                    .map_err(|_| CallGap::SignatureMismatch)?;
                let target = arguments.next().ok_or(CallGap::SignatureMismatch)?;
                let mutex = Mutex::from_operand(target)?;
                Ok(if name == "pthread_mutex_lock" {
                    Self::Acquire(mutex)
                } else {
                    Self::Release(mutex)
                })
            }
            _ => Err(CallGap::UnsupportedDeclaration.into()),
        }
    }
}

impl<B: ModuleBrand> Mutex<B> {
    fn from_operand(value: Value<'_, B, ReadOnly>) -> Result<Self, CallGap> {
        let global = local_global(value.resolve_global_reference()).ok_or(CallGap::MutexAddress)?;
        if global.is_constant() {
            return Err(CallGap::MutexAddress);
        }
        Ok(Self(global.id()))
    }
}
