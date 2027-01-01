//! One vector algorithm over independent shape components. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    ConstantFolder, Dyn, DynBrand, ElemDyn, IntType, IntValue, IntValueId, IrBuilder, IrResult,
    LenDyn, Linkage, Module, Mutable, PositionedAtEnd, VectorElement, VectorType, VectorValue,
    lanes,
};
use std::num::NonZeroU32;

type Block<'k, 'm> = IrBuilder<'k, 'm, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>;
type V<'m> = VectorValue<'m, ElemDyn, LenDyn, DynBrand>;

mod shapes {
    use super::*;
    use std::marker::PhantomData;

    pub struct Fixed;
    pub struct Scalable;
    pub struct Runtime;
    pub struct Min<const N: u32>;

    // T is the original typed element descriptor. Keep that fact even when
    // today's VectorElement::Elem has already dropped an address space.
    pub struct Shape<'m, T: VectorElement<'m, DynBrand>, F, N> {
        ty: VectorType<'m, T::Elem, LenDyn, DynBrand>,
        form: PhantomData<(F, N)>,
    }

    impl<'m, T: VectorElement<'m, DynBrand>, F, N> Shape<'m, T, F, N> {
        pub fn descriptor(&self) -> VectorType<'m, T::Elem, LenDyn, DynBrand> {
            self.ty
        }
    }

    pub fn fixed<'m, T>(t: T, n: NonZeroU32) -> Shape<'m, T, Fixed, Runtime>
    where
        T: VectorElement<'m, DynBrand, Capability = Mutable>,
    {
        Shape {
            ty: VectorType::of(t, n),
            form: PhantomData,
        }
    }
    pub fn scalable<'m, T>(t: T, n: NonZeroU32) -> Shape<'m, T, Scalable, Runtime>
    where
        T: VectorElement<'m, DynBrand, Capability = Mutable>,
    {
        Shape {
            ty: VectorType::scalable_of(t, n),
            form: PhantomData,
        }
    }
    pub fn fixed_n<'m, const N: u32, T>(t: T) -> Shape<'m, T, Fixed, Min<N>>
    where
        T: VectorElement<'m, DynBrand, Capability = Mutable>,
    {
        Shape {
            ty: VectorType::of(t, lanes::<N>()),
            form: PhantomData,
        }
    }

    type I32<'m> = IntType<'m, i32, DynBrand>;
    pub type I32Shape<'m, F, N> = Shape<'m, I32<'m>, F, N>;

    pub struct Pair<'a, 'm, F, N> {
        shape: &'a I32Shape<'m, F, N>,
        lhs: V<'m>,
        rhs: V<'m>,
    }

    pub struct Sum<F, N> {
        value: llvmkit_ir::VectorValueId<ElemDyn, LenDyn, DynBrand>,
        form: PhantomData<(F, N)>,
    }

    impl<'m, F, N> I32Shape<'m, F, N> {
        pub fn pair(&self, lhs: V<'m>, rhs: V<'m>) -> Option<Pair<'_, 'm, F, N>> {
            let expected = self.ty.as_type();
            (lhs.ty().as_type() == expected && rhs.ty().as_type() == expected).then_some(Pair {
                shape: self,
                lhs,
                rhs,
            })
        }
    }

    // The migration adapter pays the existing dynamic backend's checks.
    impl<'a, 'm, F, N> Pair<'a, 'm, F, N> {
        pub fn add(self, b: &Block<'_, 'm>) -> IrResult<Sum<F, N>> {
            let id = b.int_add_dyn(self.lhs, self.rhs, "sum")?;
            let value: V<'m> = b.resolve(id)?.try_into()?;
            // The typed inputs and the builder contract establish this relationship.
            // This assertion checks the migration adapter in the experiment only.
            assert_eq!(value.ty().as_type(), self.shape.descriptor().as_type());
            Ok(Sum {
                value: value.id(),
                form: PhantomData,
            })
        }
    }
    impl<F, N> Sum<F, N> {
        pub fn first(&self, b: &Block<'_, '_>) -> IrResult<IntValueId<i32, DynBrand>> {
            let id = b.extract_element(b.resolve(self.value)?, 0_i32, "first")?;
            let result: IntValue<'_, i32, DynBrand> = b.resolve(id)?.try_into()?;
            Ok(result.id())
        }
    }
}

use shapes::{Fixed, I32Shape, Min, Shape, fixed, fixed_n, scalable};

fn require_four<'m, T: VectorElement<'m, DynBrand>>(_: &Shape<'m, T, Fixed, Min<4>>) {}
fn require_as3<'m, F, N>(
    _: &Shape<'m, llvmkit_ir::PointerType<'m, llvmkit_ir::Space<3>, DynBrand>, F, N>,
) {
}

fn emit<'m, F, N>(
    key: &mut llvmkit_ir::LayoutToken<'m, DynBrand>,
    name: &str,
    shape: I32Shape<'m, F, N>,
) -> IrResult<()> {
    let m = key.module();
    let signature = m.function_type(m.i32_type(), [shape.descriptor().as_type(); 2])?;
    let f = key
        .globals()
        .add_function_dyn(name, signature, Linkage::External)?;
    let f = m.resolve(f)?;
    let left: V<'_> = f.param(0)?.try_into()?;
    let right: V<'_> = f.param(1)?.try_into()?;
    let different = if shape.descriptor().min_len() == lanes::<9>() {
        lanes::<8>()
    } else {
        lanes::<9>()
    };
    let other = fixed(m.i32_type(), different);
    assert!(other.pair(left, right).is_none());
    if !shape.descriptor().is_scalable() {
        assert!(
            scalable(m.i32_type(), shape.descriptor().min_len())
                .pair(left, right)
                .is_none()
        );
    }
    let entry = f.append_basic_block(key, "entry")?;
    let next_block = f.append_basic_block(key, "continuation")?;
    let b = IrBuilder::at_end(key, entry)?;
    let operands = shape.pair(left, right).unwrap();
    let sum = operands.add(&b)?;
    b.br(next_block.id())?;
    let b = IrBuilder::at_end(key, next_block)?;
    let first = sum.first(&b)?;
    let next = b.int_add(first, 1_i32, "next")?;
    b.ret(next)?;
    Ok(())
}

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("shape")?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let width = m.custom_width_int_type(37)?;
        let four = fixed_n::<4, _>(width);
        require_four(&four);
        let addresses = scalable(m.ptr_type_in::<3>(), lanes::<2>());
        require_as3(&addresses);
        let count = std::env::args()
            .nth(1)
            .map_or(lanes::<3>(), |s| s.parse().unwrap());
        let fixed_input = fixed(m.i32_type(), count);
        let scalable_input = scalable(m.i32_type(), count);
        emit(&mut key, "fixed", fixed_input)?;
        emit(&mut key, "scalable", scalable_input)?;
        emit(&mut key, "known", fixed_n::<4, _>(m.i32_type()))?;
    }
    println!("; case partial_vectors\n{}", module.verify()?);
    Ok(())
}
