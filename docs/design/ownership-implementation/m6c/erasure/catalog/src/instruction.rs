//! A closed catalog. Each selected opcode connects to one local rule family.
use crate::operator::*;
mod sealed {
    pub trait Known {}
}
pub(crate) trait Operation: sealed::Known {
    type Class: Form;
    const CODE: Opcode;
}

// Kept at the canonical instruction file even for the comparison variants.
macro_rules! operations {
    ($emit:ident) => {
        $emit! {
            Add Wrapping int_add;
            FAdd Floating fp_add;
            Sub Wrapping int_sub;
            FSub Floating fp_sub;
            Mul Wrapping int_mul;
            FMul Floating fp_mul;
            UDiv Division udiv;
            SDiv Division sdiv;
            FDiv Floating fp_div;
            URem Simple urem;
            SRem Simple srem;
            FRem Floating fp_rem;
            Shl Wrapping shl;
            LShr Division lshr;
            AShr Division ashr;
            And Simple and;
            Or BitOr or;
            Xor Simple xor;
            ICmp IntTest int_eq;
            FCmp FloatTest fp_oeq;
        }
    };
}

macro_rules! identify {
    ($($op:ident $rule:ident $method:ident;)+) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub enum Opcode { $($op),+ }
        $(
            pub(crate) struct $op;
            impl sealed::Known for $op {}
            impl Operation for $op {
                type Class=$rule;
                const CODE:Opcode=Opcode::$op;
            }
        )+
        impl Opcode {
            pub(crate) fn contract(self) -> Contract {
                match self {$(Self::$op => <$op as Operation>::Class::CONTRACT),+}
            }
        }
    }
}
operations!(identify);

#[derive(Clone, Copy)]
pub(crate) struct Row {
    pub op: Opcode,
    pub args: [usize; 2],
    pub ty: Type,
    pub flags: Property,
}

impl Row {
    pub fn operands(&self) -> impl Iterator<Item = (usize, usize)> {
        self.args.into_iter().enumerate()
    }
}
