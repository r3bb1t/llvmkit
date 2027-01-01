//! Operation-specific contracts. The issuer remains in its parent module.
use super::*;
pub use llvmkit_ir::Width;
pub(super) mod sealed {
    pub trait Input {}
    pub trait Integer {}
    pub trait Write {}
    pub trait Shape {}
}
pub trait Shape: sealed::Shape {
    type Facts: Copy;
}
impl sealed::Shape for i64 {}
impl Shape for i64 {
    type Facts = ();
}
impl sealed::Shape for f64 {}
impl Shape for f64 {
    type Facts = ();
}
impl<const N: u32> sealed::Shape for Width<N> {}
impl<const N: u32> Shape for Width<N> {
    type Facts = ();
}

#[diagnostic::on_unimplemented(message = "expected an exact integer shape, found `{Self}`")]
pub trait Integer: Shape + sealed::Integer {
    fn bits(facts: Self::Facts) -> u32;
}
impl sealed::Integer for i64 {}
impl Integer for i64 {
    fn bits(_: ()) -> u32 {
        64
    }
}
impl<const N: u32> sealed::Integer for Width<N> {}
impl<const N: u32> Integer for Width<N> {
    fn bits(_: ()) -> u32 {
        const { assert!(N >= llvmkit_ir::MIN_INT_BITS && N <= llvmkit_ir::MAX_INT_BITS) };
        N
    }
}

#[diagnostic::on_unimplemented(
    message = "expected a `{T}` operand available here, found `{Self}`",
    note = "Use an exact literal or a value from this block. Check a saved ID with `admit` first."
)]
pub trait Operand<P, T: Integer>: sealed::Input {
    fn operand(self) -> Value<P, T>;
}
impl<P, T: Integer> sealed::Input for Value<P, T> {}
impl<P, T: Integer> Operand<P, T> for Value<P, T> {
    fn operand(self) -> Self {
        self
    }
}
impl sealed::Input for i64 {}
impl<P> Operand<P, i64> for i64 {
    fn operand(self) -> Int<P> {
        Value::new(Word::Constant(self))
    }
}
impl<P> Int<P> {
    pub fn as_constant_int(self) -> Option<i64> {
        if let Word::Constant(n) = self.raw {
            Some(n)
        } else {
            None
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum Op {
    Add,
    Mul,
    And,
}
impl Op {
    pub(super) fn mnemonic(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Mul => "mul",
            Self::And => "and",
        }
    }
}
impl<P> Emitter<'_, P> {
    fn binary<T: Integer>(&mut self, op: Op, x: Value<P, T>, y: Value<P, T>) -> Value<P, T> {
        let bits = T::bits(x.facts);
        if let (Word::Constant(a), Word::Constant(b)) = (x.raw, y.raw)
            && bits == 64
        {
            let n = match op {
                Op::Add => a.wrapping_add(b),
                Op::Mul => a.wrapping_mul(b),
                Op::And => a & b,
            };
            return Value::from_parts(Word::Constant(n), x.facts);
        }
        Value::from_parts(self.push(Row::Binary(op, bits, x.raw, y.raw)), x.facts)
    }
    pub fn int_and<T: Integer>(
        &mut self,
        x: impl Operand<P, T>,
        y: impl Operand<P, T>,
    ) -> Value<P, T> {
        self.binary(Op::And, x.operand(), y.operand())
    }
    /// Add without implicit widening. A permitted fold preserves the exact shape.
    pub fn int_add<T: Integer>(
        &mut self,
        x: impl Operand<P, T>,
        y: impl Operand<P, T>,
    ) -> Value<P, T> {
        self.binary(Op::Add, x.operand(), y.operand())
    }
    pub fn int_mul<T: Integer>(
        &mut self,
        x: impl Operand<P, T>,
        y: impl Operand<P, T>,
    ) -> Value<P, T> {
        self.binary(Op::Mul, x.operand(), y.operand())
    }
}
impl<P, S: Signature, O, B: ModuleBrand> Block<'_, P, S, O, B> {
    pub fn int_and<T: Integer>(
        &mut self,
        x: impl Operand<P, T>,
        y: impl Operand<P, T>,
    ) -> Value<P, T> {
        self.emitter().int_and(x, y)
    }
    pub fn int_add<T: Integer>(
        &mut self,
        x: impl Operand<P, T>,
        y: impl Operand<P, T>,
    ) -> Value<P, T> {
        self.emitter().int_add(x, y)
    }
    pub fn int_mul<T: Integer>(
        &mut self,
        x: impl Operand<P, T>,
        y: impl Operand<P, T>,
    ) -> Value<P, T> {
        self.emitter().int_mul(x, y)
    }
}
/// Narrow, statically dispatched subset for helpers. Sealing supplies no methods.
pub trait IntegerOps<P>: sealed::Write {
    fn int_add<T: Integer>(&mut self, x: impl Operand<P, T>, y: impl Operand<P, T>) -> Value<P, T>;
    fn int_mul<T: Integer>(&mut self, x: impl Operand<P, T>, y: impl Operand<P, T>) -> Value<P, T>;
}
impl<P> sealed::Write for Emitter<'_, P> {}
impl<P, S: Signature, O, B: ModuleBrand> sealed::Write for Block<'_, P, S, O, B> {}
macro_rules! forward {
    () => {
        fn int_add<T: Integer>(
            &mut self,
            x: impl Operand<P, T>,
            y: impl Operand<P, T>,
        ) -> Value<P, T> {
            Self::int_add(self, x, y)
        }
        fn int_mul<T: Integer>(
            &mut self,
            x: impl Operand<P, T>,
            y: impl Operand<P, T>,
        ) -> Value<P, T> {
            Self::int_mul(self, x, y)
        }
    };
}
impl<P> IntegerOps<P> for Emitter<'_, P> {
    forward!();
}
impl<P, S: Signature, O, B: ModuleBrand> IntegerOps<P> for Block<'_, P, S, O, B> {
    forward!();
}

mod width;
pub use width::*;
