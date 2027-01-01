//! Rust access probes on d16a033b. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    IntoErasedValue, IrResult, IsValue, Module, ModuleBrand, ModuleRef, Value, ValueId, ViewIn,
};

fn universal<'m, B: ModuleBrand, V: IsValue<'m, B>>(x: V) -> Value<'m, B, V::Capability> {
    x.as_erased()
}

fn hidden<'m, B: ModuleBrand, V: IntoErasedValue<'m, B>>(
    m: ModuleRef<'m, B>,
    x: V,
) -> IrResult<Value<'m, B>> {
    x.into_erased_value(m)
}

fn projected<'m, B: ModuleBrand>(
    x: <ValueId<B> as ViewIn<'m, B>>::View<llvmkit_ir::Mutable>,
) -> ValueId<B> {
    x.id()
}

fn main() -> IrResult<()> {
    let mut owner = Module::dynamic("routes")?;
    let token = owner.layout_token();
    let ir = token.module();
    let x = ir.i64_type().const_int(3_i64);
    let a = universal(x);
    let b = hidden(ir.into(), x)?;
    let id = projected(b);
    assert_eq!(a.id(), id);
    assert_eq!(ir.resolve(id)?.id(), id);
    Ok(())
}
