//! External D7 caller. LLVM checks cross-module uses in lib/IR/Verifier.cpp.
//! The Rust storage and lifetime questions have no direct C++ test equivalent.
#![forbid(unsafe_code)]

use generativity::make_guard;
use llvmkit_ir::{
    BrandError, DynBrand, IntValueId, IrBuilder, IrError, IrResult, Linkage, Module, ModuleBrand,
};
use std::collections::HashMap;

// Use the real typed builder. The returned ID survives the protected point,
// the builder, and the layout loan.
fn emit<B: ModuleBrand>(module: &mut Module<B>, name: &str) -> IrResult<IntValueId<i64, B>> {
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.resolve(
        layout
            .globals()
            .add_typed_function::<i64, (i64,), _>(name, Linkage::External)?,
    )?;
    let (x,) = function.params();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let mut builder = IrBuilder::new_for::<i64>(&mut layout).try_position_at_end(entry)?;
    let twice = builder.int_add(x, x, "twice")?;
    let sum = builder.with_position(|here| {
        let earlier = here.available_value(twice)?;
        let input = here.available_value(x.id())?;
        Ok(here.int_add(earlier, input)?.id())
    })?;
    builder.ret(sum)?;
    Ok(sum)
}

// A caller-side model of persistent type labels without a per-label claim.
// The payload still uses real DynBrand storage and checked resolution.
mod labeled {
    use super::*;
    use generativity::Guard;
    use std::marker::PhantomData;

    type Invariant<T> = PhantomData<fn(T) -> T>;
    pub struct Role<R>(Invariant<R>);
    pub struct Local<'id>(Invariant<&'id ()>);
    pub struct Owner<K>(Module<DynBrand>, Invariant<K>);
    pub struct Saved<K>(IntValueId<i64, DynBrand>, Invariant<K>);

    impl<K> Copy for Saved<K> {}

    impl<K> Clone for Saved<K> {
        fn clone(&self) -> Self {
            *self
        }
    }

    // Keep the constructors disjoint. Even role::<Local<'a>>() produces
    // Owner<Role<Local<'a>>>. It cannot mint an Owner<Local<'a>>.
    pub fn role<R: 'static>() -> IrResult<Owner<Role<R>>> {
        Ok(Owner(Module::dynamic("role")?, PhantomData))
    }

    pub fn local<'id>(_: Guard<'id>) -> IrResult<Owner<Local<'id>>> {
        Ok(Owner(Module::dynamic("local")?, PhantomData))
    }

    pub fn scoped<T>(run: impl for<'id> FnOnce(Owner<Local<'id>>) -> IrResult<T>) -> IrResult<T> {
        run(Owner(Module::dynamic("scoped")?, PhantomData))
    }

    impl<K> Owner<K> {
        pub fn emit(&mut self, name: &str) -> IrResult<Saved<K>> {
            Ok(Saved(super::emit(&mut self.0, name)?, PhantomData))
        }

        pub fn inspect(&self, saved: &Saved<K>) -> IrResult<()> {
            let value = self.0.resolve(saved.0)?;
            assert_eq!(value.id(), saved.0);
            Ok(())
        }
    }
}

enum Source {}
enum Output {}
impl ModuleBrand for Source {}
impl ModuleBrand for Output {}

fn registered() -> IrResult<()> {
    let mut source = Module::branded::<Source, _>("input")?;
    let mut output = Module::branded::<Output, _>("output")?;
    let original = emit(&mut source, "input")?;
    let rebuilt = emit(&mut output, "output")?;
    let source = source.verify()?;
    let output = output.verify()?;
    let mut table = HashMap::from([(0, rebuilt)]);
    table.insert(1, rebuilt);
    assert_eq!(source.resolve(original)?.id(), original);
    assert_eq!(output.resolve(table[&1])?.id(), rebuilt);
    Ok(())
}

fn across_visits<K>(module: &mut labeled::Owner<K>) -> IrResult<labeled::Saved<K>> {
    let first = module.emit("first")?;
    let second = module.emit("second")?;
    module.inspect(&first)?;
    module.inspect(&second)?;
    Ok(first)
}

fn require_static<T: 'static>(_: &T) {}
fn require_storable_id<T: 'static + Copy>(_: T) {}

// Exercise the real public constructors in this disposable process. The
// registry and the dynamic constructor currently accept the same brand.
fn dynamic_retirement() -> IrResult<()> {
    let mut once = Module::branded_once::<DynBrand, _>("registered")?;
    let saved = emit(&mut once, "f")?;
    let simultaneous: Module<DynBrand> = Module::dynamic("simultaneous")?;
    assert_ne!(once.id(), simultaneous.id());
    assert!(matches!(
        Module::branded::<DynBrand, _>("again"),
        Err(BrandError::InUse { .. })
    ));
    drop(once);
    assert!(matches!(
        Module::branded::<DynBrand, _>("later"),
        Err(BrandError::Retired { .. })
    ));
    let mut successor: Module<DynBrand> = Module::dynamic("later")?;
    let own = emit(&mut successor, "f")?;
    successor.resolve(own)?;
    assert!(matches!(
        successor.resolve(saved),
        Err(IrError::ForeignValueId)
    ));
    println!("COUNTEREXAMPLE retired DynBrand still has live and later dynamic instances");
    Ok(())
}

// Compare the same toy source operation with a literal and a parameter.
// LLVM IRBuilder.h, CreateAdd, can return the folder's value immediately.
fn double_twice() -> IrResult<()> {
    for literal in [true, false] {
        let mut module = Module::dynamic("report")?;
        let result: IntValueId<i64, DynBrand> = {
            let mut layout = module.layout_token();
            let ir = layout.module();
            let id = layout
                .globals()
                .add_typed_function::<i64, (i64,), _>("quadruple", Linkage::External)?;
            let function = ir.resolve(id)?;
            let (x,) = function.params();
            let entry = function.append_basic_block(&mut layout, "entry")?;
            let block = IrBuilder::new_for::<i64>(&mut layout).try_position_at_end(entry)?;
            let first = if literal {
                block.int_add(3_i64, 3_i64, "first")?
            } else {
                block.int_add(x, x, "first")?
            };
            let second = block.int_add(first, first, "second")?;
            block.ret(second)?;
            second
        };
        module.resolve(result)?;
        let text = module.verify()?.to_string();
        if literal {
            assert!(text.contains("ret i64 12") && !text.contains("add i64"));
        } else {
            assert_eq!(text.matches("add i64").count(), 2);
        }
    }
    println!("PASS same source operation with a typed result and zero or two LLVM adds");
    Ok(())
}

fn main() -> IrResult<()> {
    double_twice()?;
    registered()?;
    let mut a = Module::dynamic("a")?;
    let mut b = Module::dynamic("b")?;
    let x = emit(&mut a, "f")?;
    let y = emit(&mut b, "f")?;
    let mut mixed = HashMap::from([(0, y)]);
    mixed.insert(1, x); // No writer survives here. Rust accepts the foreign ID.
    assert!(matches!(b.resolve(mixed[&1]), Err(IrError::ForeignValueId)));
    assert_eq!(a.resolve(x)?.id(), x);
    assert!(a.verify()?.to_string().contains("add i64"));
    let _verified = b.verify()?;

    let mut source = labeled::role::<Source>()?;
    let mut output = labeled::role::<Output>()?;
    let input_id = across_visits(&mut source)?;
    let output_id = across_visits(&mut output)?;
    source.inspect(&input_id)?;
    output.inspect(&output_id)?;
    let mut results = HashMap::from([(0, output_id)]);
    results.insert(1, output.emit("third")?);
    output.inspect(&results[&1])?;
    let jobs = vec![source, labeled::role::<Source>()?];
    assert!(matches!(
        jobs[1].inspect(&input_id),
        Err(IrError::ForeignValueId)
    ));
    jobs[0].inspect(&input_id)?;
    require_static(&jobs);
    require_storable_id(input_id);

    make_guard!(first);
    make_guard!(second);
    let mut left = labeled::local(first)?;
    let mut right = labeled::local(second)?;
    let saved = across_visits(&mut left)?;
    let other = across_visits(&mut right)?;
    left.inspect(&saved)?;
    right.inspect(&other)?;
    labeled::scoped(|mut outer| {
        let retained = across_visits(&mut outer)?;
        labeled::scoped(|mut inner| {
            let own = across_visits(&mut inner)?;
            inner.inspect(&own)
        })?;
        outer.inspect(&retained)
    })?;
    dynamic_retirement()?;
    println!("PASS real IR, mixed map, role checks and fresh owners across writer visits");
    Ok(())
}
