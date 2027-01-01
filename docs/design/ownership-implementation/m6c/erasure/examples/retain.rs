//! Retain an operation's known result without narrowing, including across loans.
//! Rust-only bridge probe. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    ConstantFolder, DynBrand, IntDyn, IntPredicate, IntType, IntValueId, IrBuilder, IrError,
    IrResult, Linkage, Module, PositionedAtEnd, StaticIntWidth,
};

type Block<'k, 'm> = IrBuilder<'k, 'm, DynBrand, ConstantFolder, PositionedAtEnd, bool>;
type Id<W> = IntValueId<W, DynBrand>;

mod integer {
    use super::*;
    use std::marker::PhantomData;

    // The existing dynamic API returns the actual object ID. Preserve the
    // producer's marker alongside it. There is no public retagging function.
    #[derive(Copy, Clone)]
    pub struct Exact<W: StaticIntWidth> {
        object: Id<IntDyn>,
        width: PhantomData<fn(W) -> W>,
    }

    impl<W: StaticIntWidth> Exact<W> {
        pub fn known(x: Id<W>) -> Self {
            Self {
                object: x.as_dyn(),
                width: PhantomData,
            }
        }

        pub fn trunc<'m>(
            b: &Block<'_, 'm>,
            x: Id<IntDyn>,
            to: IntType<'m, W, DynBrand>,
        ) -> IrResult<Self> {
            let object = b.trunc_dyn(x, to.as_dyn(), "low")?;
            Ok(Self {
                object,
                width: PhantomData,
            })
        }

        pub fn add(self, b: &Block<'_, '_>, other: Self) -> IrResult<Self> {
            let object = b.int_add(self.object, other.object, "add")?;
            Ok(Self {
                object,
                width: PhantomData,
            })
        }

        pub fn equal(self, b: &Block<'_, '_>, other: Self) -> IrResult<Id<bool>> {
            b.int_cmp(IntPredicate::Eq, self.object, other.object, "same")
        }
    }
}

use integer::Exact;

fn repeat<W: StaticIntWidth>(
    b: &Block<'_, '_>,
    mut x: Exact<W>,
    step: Exact<W>,
    n: usize,
) -> IrResult<Exact<W>> {
    for _ in 0..n {
        x = x.add(b, step)?;
    }
    Ok(x)
}

struct State {
    low: Exact<i8>,
    step: Exact<i8>,
}

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("retain")?;
    let mut foreign = Module::dynamic("foreign")?;
    let other = {
        let mut key = foreign.layout_token();
        let f = key
            .globals()
            .add_typed_function::<i8, (i8,), _>("other", Linkage::External)?;
        Exact::known(key.module().resolve(f)?.params().0.id())
    };
    {
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<bool, (i64, i8), _>("retain", Linkage::External)?;
        let f = m.resolve(f)?;
        let (x, step) = f.params();
        let entry = f.append_basic_block(&mut key, "entry")?;
        let tail = f.append_basic_block(&mut key, "tail")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        // Simulate a runtime integer input. Static narrowing has separate controls.
        let dynamic = x.id().as_dyn();
        let low = Exact::trunc(&b, dynamic, m.i8_type())?;
        let state = State {
            low,
            step: Exact::known(step.id()),
        };
        let constant = b.int_add(258_i64, 1_i64, "constant")?;
        let folded = Exact::trunc(&b, constant.as_dyn(), m.i8_type())?;
        b.br(tail.id())?;
        let b = IrBuilder::at_end(&mut key, tail)?;
        assert!(matches!(
            state.low.add(&b, other),
            Err(IrError::ForeignValueId)
        ));
        let next = repeat(&b, state.low, state.step, 2)?;
        let same = next.equal(&b, folded)?;
        b.ret(same)?;
    }
    println!("; case retain\n{}", module.verify()?);
    Ok(())
}
