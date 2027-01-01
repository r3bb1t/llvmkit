//! Exact descriptor identity and role-specific use. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{Capability, IrError, IrResult, Module, ModuleBrand, PoisonValue, Type};

// Compile-only access probe. In particular C need not be Mutable.
pub fn materialize<'m, B: ModuleBrand, C: Capability>(t: Type<'m, B, C>) -> PoisonValue<'m, B, C> {
    t.poison()
}

fn main() -> IrResult<()> {
    let left = Module::dynamic("types")?;
    let right = Module::dynamic("other")?;
    let a = left.i32_type().as_type();
    let b = left.i64_type().as_type();
    let c = right.i32_type().as_type();
    let signature = left.function_type(left.void_type(), [a, b, a])?;
    let observed: Vec<_> = signature.params().collect();
    assert_eq!(observed, [a, b, a]);
    assert_eq!(a.kind(), c.kind());
    assert!(!observed.contains(&c));
    assert!(matches!(
        left.struct_type([a, c]),
        Err(IrError::ForeignType)
    ));
    assert!(signature.return_type().is_void());
    assert!(!signature.return_type().is_valid_function_argument());
    Ok(())
}
