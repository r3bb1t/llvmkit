//! Two simultaneous exact families with identical production markers.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    ConstantFolder, Dyn, DynBrand, IntDyn, IntPredicate, IntValue, IntValueId, IrBuilder, IrError,
    IrResult, Linkage, Module, PositionedAtEnd, VectorType, lanes,
};

type Id = IntValueId<IntDyn, DynBrand>;
type Block<'a, 'm> = IrBuilder<'a, 'm, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>;

mod equality {
    use super::*;
    use std::marker::PhantomData;

    // The private bundle retains a fact about both endpoints. Its fields never escape separately
    // as branded evidence. Movement and a new writer loan cannot change either integer's type.
    #[derive(Clone, Copy)]
    pub struct Group(Id, Id);
    #[derive(Clone, Copy)]
    pub struct Term<'s>(Id, PhantomData<fn(&'s ()) -> &'s ()>);

    impl Group {
        pub fn admit(b: &Block<'_, '_>, x: Id, y: Id) -> IrResult<Option<Self>> {
            let left = b.resolve(x)?;
            let right = b.resolve(y)?;
            Ok((left.ty() == right.ty()).then_some(Self(x, y)))
        }

        pub fn open<R>(
            self,
            b: &Block<'_, '_>,
            use_it: impl for<'s> FnOnce(Term<'s>, Term<'s>) -> R,
        ) -> IrResult<R> {
            // Existing backend checks owner and liveness. This is a straight-line two-block case.
            b.resolve(self.0)?;
            b.resolve(self.1)?;
            Ok(use_it(Term(self.0, PhantomData), Term(self.1, PhantomData)))
        }

        // Dynamic join between unrelated packages needs exactly the missing equality.
        pub fn joined(self, b: &Block<'_, '_>, other: Self) -> IrResult<Option<Self>> {
            Self::admit(b, self.0, other.0)
        }
    }

    impl<'s> Term<'s> {
        pub fn plus(self, b: &Block<'_, '_>, y: Self) -> IrResult<Self> {
            Ok(Self(b.int_add(self.0, y.0, "next")?, PhantomData))
        }
        pub fn keep(self, y: Self) -> Group {
            Group(self.0, y.0)
        }
        pub fn equal(self, b: &Block<'_, '_>, y: Self) -> IrResult<IntValueId<bool, DynBrand>> {
            b.int_cmp(IntPredicate::Eq, self.0, y.0, "eq")
        }
    }
}
use equality::{Group, Term};

fn steps<'s>(b: &Block<'_, '_>, mut x: Term<'s>, delta: Term<'s>) -> IrResult<Term<'s>> {
    for _ in 0..3 {
        x = x.plus(b, delta)?;
    }
    Ok(x)
}

fn main() -> IrResult<()> {
    let mut graph = Module::dynamic("relations")?;
    let mut foreign = Module::dynamic("other")?;
    let saved;
    {
        let mut key = graph.layout_token();
        let m = key.module();
        let t = m.custom_width_int_type(37)?.as_type();
        let narrow_ty = m.custom_width_int_type(11)?;
        let tiny = narrow_ty.as_type();
        let a = key.types().opaque_struct("First")?;
        let c = key.types().opaque_struct("Second")?;
        let a = key.types().set_struct_body(a, [t], false)?;
        let c = key.types().set_struct_body(c, [t], false)?;
        assert_ne!(a.as_type(), c.as_type());
        let fixed = VectorType::of(m.i32_type(), lanes::<4>()).as_type();
        assert_ne!(
            fixed,
            VectorType::scalable_of(m.i32_type(), lanes::<4>()).as_type()
        );
        assert_ne!(fixed, VectorType::of(m.i32_type(), lanes::<8>()).as_type());
        assert_ne!(
            m.ptr_type_in::<3>().as_type(),
            m.ptr_type_in::<5>().as_type()
        );
        let sig = m.function_type(m.bool_type(), [t, t, tiny])?;
        let f = key
            .globals()
            .add_function_dyn("two", sig, Linkage::External)?;
        let f = m.resolve(f)?;
        let param = |n| -> IrResult<Id> {
            let p: IntValue<'_, IntDyn, DynBrand> = f.param(n)?.try_into()?;
            Ok(p.id())
        };
        let entry = f.append_basic_block(&mut key, "entry")?;
        let next = f.append_basic_block(&mut key, "next_block")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        let wide = Group::admit(&b, param(0)?, param(1)?)?.unwrap();
        let cut = b.trunc_dyn(param(0)?, narrow_ty, "cut")?;
        let narrow = Group::admit(&b, param(2)?, cut)?.unwrap();
        assert!(wide.joined(&b, narrow)?.is_none());
        let (wide_out, narrow_out) = wide.open(&b, |x, y| {
            narrow.open(&b, |p, q| -> IrResult<_> {
                let sum = steps(&b, x, y)?;
                let small = steps(&b, p, q)?;
                Ok((sum.keep(y), small.keep(q)))
            })?
        })??;
        saved = wide_out;
        b.br(next.id())?;
        let b = IrBuilder::at_end(&mut key, next)?;
        let independent = Group::admit(&b, param(1)?, param(0)?)?.unwrap();
        let combined = saved.joined(&b, independent)?.unwrap();
        let status = combined.open(&b, |x, y| x.equal(&b, y))??;
        assert!(saved.joined(&b, narrow_out)?.is_none());
        b.ret(status)?;
    }
    {
        let mut key = foreign.layout_token();
        let m = key.module();
        let sig = m.function_type(m.bool_type(), [m.bool_type().as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("foreign", sig, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        assert!(matches!(
            saved.open(&b, |_, _| ()),
            Err(IrError::ForeignValueId)
        ));
        b.ret(m.bool_type().const_int(false))?;
    }
    println!("; case relations\n{}", graph.verify()?);
    Ok(())
}
