//! Descriptor inspection and restricted admission, deliberately a scalar ABI subset.
//! See UPSTREAM.md. No claims about complete signature validity.
#![forbid(unsafe_code)]
use llvmkit_ir::{DynBrand, FunctionType, IrError, IrResult, Module, Type};

mod scalar_abi {
    use super::*;

    #[derive(Debug, PartialEq)]
    pub enum Rejection {
        Foreign,
        InvalidPosition,
        Restricted,
        OutsideSubset,
    }

    pub struct Parameter<'m>(Type<'m, DynBrand>);
    pub struct ResultType<'m>(Type<'m, DynBrand>);

    fn scalar(t: Type<'_, DynBrand>) -> Result<(), Rejection> {
        if t.is_metadata() || t.is_token() {
            return Err(Rejection::Restricted);
        }
        if t.is_integer() || t.is_floating_point() || t.is_pointer() {
            Ok(())
        } else {
            Err(Rejection::OutsideSubset)
        }
    }
    pub fn parameter<'m>(
        m: &'m Module<DynBrand>,
        t: Type<'m, DynBrand>,
    ) -> Result<Parameter<'m>, Rejection> {
        if m.id() != t.module().id() {
            return Err(Rejection::Foreign);
        }
        if !t.is_valid_function_argument() {
            return Err(Rejection::InvalidPosition);
        }
        scalar(t)?;
        Ok(Parameter(t))
    }
    pub fn returns<'m>(
        m: &'m Module<DynBrand>,
        t: Type<'m, DynBrand>,
    ) -> Result<ResultType<'m>, Rejection> {
        if m.id() != t.module().id() {
            return Err(Rejection::Foreign);
        }
        if !t.is_valid_function_return() {
            return Err(Rejection::InvalidPosition);
        }
        if !t.is_void() {
            scalar(t)?;
        }
        Ok(ResultType(t))
    }
    // Independently admitted arguments can still belong to different modules.
    // The owner's existing constructor checks this composition.
    pub fn signature<'m>(
        m: &'m Module<DynBrand>,
        result: &ResultType<'m>,
        arg: &Parameter<'m>,
    ) -> IrResult<FunctionType<'m, DynBrand>> {
        m.function_type(result.0, [arg.0])
    }
}

use scalar_abi::{Rejection, parameter, returns, signature};
fn main() -> IrResult<()> {
    let m = Module::dynamic("caller")?;
    let other = Module::dynamic("other")?;
    let void = m.void_type().as_type();
    let token = m.token_type().as_type();
    let meta = m.metadata_type().as_type();
    let label = m.label_type().as_type();
    let vector = m.vector_type_n::<i32, 4>().as_type();
    assert!(void.is_valid_function_return());
    assert!(!void.is_valid_function_argument());
    assert!(
        token.is_first_class()
            && token.is_valid_function_argument()
            && token.is_valid_function_return()
    );
    assert!(meta.is_first_class() && meta.is_valid_function_argument());
    assert!(label.is_first_class() && !label.is_valid_function_argument());
    assert!(vector.is_valid_function_argument() && !vector.is_valid_vector_element());
    assert!(matches!(
        parameter(&m, void),
        Err(Rejection::InvalidPosition)
    ));
    assert!(matches!(parameter(&m, token), Err(Rejection::Restricted)));
    assert!(matches!(returns(&m, token), Err(Rejection::Restricted)));
    assert!(matches!(parameter(&m, meta), Err(Rejection::Restricted)));
    assert!(matches!(
        parameter(&m, vector),
        Err(Rejection::OutsideSubset)
    ));
    let foreign = other.i32_type().as_type();
    assert!(matches!(parameter(&m, foreign), Err(Rejection::Foreign)));
    let ret = returns(&m, void).unwrap();
    let arg = parameter(&m, m.i32_type().as_type()).unwrap();
    let sig = signature(&m, &ret, &arg)?;
    assert_eq!(sig.params().next(), Some(m.i32_type().as_type()));
    assert_eq!(sig.return_type(), void);
    let elsewhere = parameter(&other, foreign).unwrap();
    assert!(matches!(
        signature(&m, &ret, &elsewhere),
        Err(IrError::ForeignType)
    ));
    Ok(())
}
