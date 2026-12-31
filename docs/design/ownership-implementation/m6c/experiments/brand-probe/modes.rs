//! External type experiment for D7. Solely a client of llvmkit.
//! Functions in this model take and return i64.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    self as ir, BrandError, DynBrand, IrBuilder, IrResult, Linkage, ModuleBrand, ModuleIdExhausted,
    UniqueBrand,
};
use std::marker::PhantomData;

type Invariant<T> = PhantomData<fn(T) -> T>;

/// Reuse the label across modules. Each module owns its own IR.
pub struct Reusable<R>(Invariant<R>);

mod sealed {
    pub trait Allowed {}
    impl<R: llvmkit_ir::UniqueBrand> Allowed for R {}
    impl<R: llvmkit_ir::UniqueBrand> Allowed for super::Reusable<R> {}
}

pub trait Brand: sealed::Allowed + 'static {
    type Storage: ModuleBrand;
}

impl<R: UniqueBrand> Brand for R {
    type Storage = R;
}

impl<R: UniqueBrand> Brand for Reusable<R> {
    type Storage = DynBrand;
}

pub struct Module<B: Brand>(ir::Module<B::Storage>, Invariant<B>);
pub struct Block<B: Brand>(ir::BlockId<i64, B::Storage>, Invariant<B>);
pub struct Integer<B: Brand>(ir::IntValueId<i64, B::Storage>, Invariant<B>);

/// Test observations for a completed function. The `admission` field
/// records the separate attempt to admit an older operand at its entry.
pub struct Observation<B: Brand> {
    pub block: Block<B>,
    pub result: Integer<B>,
    pub admission: Option<IrResult<()>>,
}

impl<B: Brand> Copy for Integer<B> {}
impl<B: Brand> Clone for Integer<B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: Brand> Copy for Block<B> {}
impl<B: Brand> Clone for Block<B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: UniqueBrand> Module<R> {
    pub fn new(name: &str) -> Result<Self, BrandError> {
        Ok(Self(ir::Module::branded::<R, _>(name)?, PhantomData))
    }

    pub fn once(name: &str) -> Result<Self, BrandError> {
        Ok(Self(ir::Module::branded_once::<R, _>(name)?, PhantomData))
    }

    pub fn reusable(name: &str) -> Result<Module<Reusable<R>>, ModuleIdExhausted> {
        Ok(Module(ir::Module::dynamic(name)?, PhantomData))
    }
}

impl<B: Brand> Module<B> {
    pub fn observe(&self, value: Integer<B>) -> IrResult<()> {
        self.0.resolve(value.0)?;
        Ok(())
    }

    pub fn observe_block(&self, block: Block<B>) -> IrResult<()> {
        self.0.resolve(block.0)?;
        Ok(())
    }

    pub fn begin(&mut self, name: &str) -> IrResult<(Block<B>, Integer<B>)> {
        let mut layout = self.0.layout_token();
        let module = layout.module();
        let function = module.resolve(
            layout
                .globals()
                .add_typed_function::<i64, (i64,), _>(name, Linkage::External)?,
        )?;
        let (input,) = function.params();
        let entry = function.append_basic_block(&mut layout, "entry")?;
        let block = Block(entry.id(), PhantomData);
        let writer = IrBuilder::new_for::<i64>(&mut layout).try_position_at_end(entry)?;
        let x = writer.int_add(input, 1i64, "x")?;
        Ok((block, Integer(x, PhantomData)))
    }

    /// Borrow the module again. If given an earlier definition, report
    /// whether the protected point can use it in the reopened block.
    pub fn complete(
        &mut self,
        (block, x): (Block<B>, Integer<B>),
        earlier: Option<Integer<B>>,
    ) -> IrResult<Observation<B>> {
        let mut layout = self.0.layout_token();
        let mut writer = IrBuilder::new_for::<i64>(&mut layout).position_at_end_dyn(block.0)?;
        let (result, check) = writer.with_position(|here| {
            let check = earlier.map(|old| here.available_value(old.0).map(|_| ()));
            let value = here.available_value(x.0)?;
            Ok((here.int_add(value, value)?.id(), check))
        })?;
        writer.ret(result)?;
        Ok(Observation {
            block,
            result: Integer(result, PhantomData),
            admission: check,
        })
    }

    pub fn finish(self) -> IrResult<String> {
        self.0.verify().map(|module| module.to_string())
    }
}
