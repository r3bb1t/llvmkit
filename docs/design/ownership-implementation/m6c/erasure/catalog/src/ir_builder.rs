use crate::instruction::*;
use crate::operator::*;
use std::marker::PhantomData;

type Invariant<T> = PhantomData<fn(T) -> T>;
#[derive(Clone, Copy)]
pub struct Operand<'g, T: Scalar>(usize, Invariant<(&'g (), T)>);
pub struct Builder<'g> {
    pub(crate) entries: Vec<Entry>,
    pub(crate) uses: Vec<(usize, usize, usize)>,
    domain: Invariant<&'g ()>,
    hook: Option<Hook>,
}

pub(crate) enum Entry {
    Parameter(Type),
    Instruction(Row),
}
impl Entry {
    pub(crate) fn ty(&self) -> Type {
        match self {
            Self::Parameter(t) => *t,
            Self::Instruction(row) => row.ty,
        }
    }
}

pub fn scope<R>(f: impl for<'g> FnOnce(&mut Builder<'g>) -> R) -> R {
    f(&mut Builder {
        entries: Vec::new(),
        uses: Vec::new(),
        domain: PhantomData,
        hook: None,
    })
}

pub struct Observation {
    pub opcode: Opcode,
    pub family: Family,
    pub result: Type,
    pub flags: Property,
}

impl<'g> Builder<'g> {
    pub fn parameter<T: Scalar>(&mut self) -> Operand<'g, T> {
        let key = self.entries.len();
        self.entries.push(Entry::Parameter(T::TY));
        Operand(key, PhantomData)
    }

    pub fn observe<T: Scalar>(&self, x: Operand<'g, T>) -> Option<Observation> {
        let Entry::Instruction(row) = self.entries.get(x.0)? else {
            return None;
        };
        Some(Observation {
            opcode: row.op,
            family: row.op.contract().family,
            result: row.ty,
            flags: row.flags,
        })
    }
    pub fn last_hook(&self) -> Option<Hook> {
        self.hook
    }

    pub fn occurrences<T: Scalar>(&self, x: Operand<'g, T>) -> usize {
        self.uses.iter().filter(|(def, _, _)| *def == x.0).count()
    }

    // A recording NoFolder. The earlier folding trial tests the replacement path.
    fn emit<O: Operation, T: Scalar>(
        &mut self,
        x: Operand<'g, T>,
        y: Operand<'g, T>,
        properties: <O::Class as Form>::Flags,
    ) -> Operand<'g, <O::Class as Allows<T>>::Out>
    where
        O::Class: Allows<T>,
    {
        let rule = O::Class::CONTRACT;
        self.hook = Some(rule.direct);
        let flags = if properties.set() {
            rule.property
        } else {
            Property::None
        };
        let row = Row {
            op: O::CODE,
            args: [x.0, y.0],
            ty: <O::Class as Allows<T>>::Out::TY,
            flags,
        };
        let key = self.entries.len();
        for (ordinal, def) in row.operands() {
            self.uses.push((def, key, ordinal));
        }
        self.entries.push(Entry::Instruction(row));
        Operand(key, PhantomData)
    }

    pub fn int_add_with<T: Integer>(
        &mut self,
        x: Operand<'g, T>,
        y: Operand<'g, T>,
        p: Wrap,
    ) -> Operand<'g, T> {
        self.emit::<Add, T>(x, y, p)
    }
    pub fn udiv_with<T: Integer>(
        &mut self,
        x: Operand<'g, T>,
        y: Operand<'g, T>,
        p: Exact,
    ) -> Operand<'g, T> {
        self.emit::<UDiv, T>(x, y, p)
    }
    pub fn or_with<T: Integer>(
        &mut self,
        x: Operand<'g, T>,
        y: Operand<'g, T>,
        p: Disjoint,
    ) -> Operand<'g, T> {
        self.emit::<Or, T>(x, y, p)
    }
    pub fn int_eq_with<T: Integer>(
        &mut self,
        x: Operand<'g, T>,
        y: Operand<'g, T>,
        p: Sign,
    ) -> Operand<'g, bool> {
        self.emit::<ICmp, T>(x, y, p)
    }
    pub fn fp_add_with<T: Float>(
        &mut self,
        x: Operand<'g, T>,
        y: Operand<'g, T>,
        p: Fast,
    ) -> Operand<'g, T> {
        self.emit::<FAdd, T>(x, y, p)
    }
    // Regular methods begin.
    /// Emit Add with matching operands.
    pub fn int_add<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<Add, T>(x, y, Default::default())
    }
    /// Emit FAdd with matching operands.
    pub fn fp_add<T: Float>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<FAdd, T>(x, y, Default::default())
    }
    /// Emit Sub with matching operands.
    pub fn int_sub<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<Sub, T>(x, y, Default::default())
    }
    /// Emit FSub with matching operands.
    pub fn fp_sub<T: Float>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<FSub, T>(x, y, Default::default())
    }
    /// Emit Mul with matching operands.
    pub fn int_mul<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<Mul, T>(x, y, Default::default())
    }
    /// Emit FMul with matching operands.
    pub fn fp_mul<T: Float>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<FMul, T>(x, y, Default::default())
    }
    /// Emit UDiv with matching operands.
    pub fn udiv<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<UDiv, T>(x, y, Default::default())
    }
    /// Emit SDiv with matching operands.
    pub fn sdiv<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<SDiv, T>(x, y, Default::default())
    }
    /// Emit FDiv with matching operands.
    pub fn fp_div<T: Float>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<FDiv, T>(x, y, Default::default())
    }
    /// Emit URem with matching operands.
    pub fn urem<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<URem, T>(x, y, Default::default())
    }
    /// Emit SRem with matching operands.
    pub fn srem<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<SRem, T>(x, y, Default::default())
    }
    /// Emit FRem with matching operands.
    pub fn fp_rem<T: Float>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<FRem, T>(x, y, Default::default())
    }
    /// Emit Shl with matching operands.
    pub fn shl<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<Shl, T>(x, y, Default::default())
    }
    /// Emit LShr with matching operands.
    pub fn lshr<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<LShr, T>(x, y, Default::default())
    }
    /// Emit AShr with matching operands.
    pub fn ashr<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<AShr, T>(x, y, Default::default())
    }
    /// Emit And with matching operands.
    pub fn and<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<And, T>(x, y, Default::default())
    }
    /// Emit Or with matching operands.
    pub fn or<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<Or, T>(x, y, Default::default())
    }
    /// Emit Xor with matching operands.
    pub fn xor<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<Xor, T>(x, y, Default::default())
    }
    /// Emit ICmp with matching operands.
    pub fn int_eq<T: Integer>(
        &mut self,
        x: Operand<'g, T>,
        y: Operand<'g, T>,
    ) -> Operand<'g, bool> {
        self.emit::<ICmp, T>(x, y, Default::default())
    }
    /// Emit FCmp with matching operands.
    pub fn fp_oeq<T: Float>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, bool> {
        self.emit::<FCmp, T>(x, y, Default::default())
    }
    // Regular methods end.
}
