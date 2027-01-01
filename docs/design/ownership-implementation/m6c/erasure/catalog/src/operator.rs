//! Scalar subset. Flags model one bit per family, never a public untyped bitmask.
mod sealed {
    pub trait Scalar {}
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    I32,
    I64,
    I1,
    F32,
    F64,
}
pub trait Scalar: Copy + sealed::Scalar {
    const TY: Type;
}
pub trait Integer: Scalar {}
pub trait Float: Scalar {}
macro_rules! scalar {
    ($ty:ty, $name:ident, $kind:ident) => {
        impl sealed::Scalar for $ty {}
        impl Scalar for $ty {
            const TY: Type = Type::$name;
        }
        impl $kind for $ty {}
    };
}
scalar!(i32, I32, Integer);
scalar!(i64, I64, Integer);
scalar!(bool, I1, Integer);
scalar!(f32, F32, Float);
scalar!(f64, F64, Float);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Integer,
    Float,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projection {
    Same,
    Predicate,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    Plain,
    NoWrap,
    Exact,
    FastMath,
    Cmp,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    None,
    Wrap,
    Exact,
    Disjoint,
    Fast,
    Sign,
}
pub(crate) trait Properties: Default {
    const CLASS: Property;
    fn set(self) -> bool;
}
macro_rules! flags {
    ($name:ident,$field:ident) => {
        #[derive(Default)]
        pub struct $name {
            pub $field: bool,
        }
        impl Properties for $name {
            const CLASS: Property = Property::$name;
            fn set(self) -> bool {
                self.$field
            }
        }
    };
}
flags!(Wrap, nsw);
flags!(Exact, exact);
flags!(Disjoint, disjoint);
flags!(Fast, nnan);
flags!(Sign, samesign);
#[derive(Default)]
pub(crate) struct NoneSet;
impl Properties for NoneSet {
    const CLASS: Property = Property::None;
    fn set(self) -> bool {
        false
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Contract {
    pub family: Family,
    pub result: Projection,
    pub property: Property,
    pub direct: Hook,
}

pub(crate) trait Form {
    type Flags: Properties;
    const CONTRACT: Contract;
}
pub(crate) trait Allows<T: Scalar>: Form {
    type Out: Scalar;
}

macro_rules! output {
    (Same, $t:ty) => {
        $t
    };
    (Predicate, $t:ty) => {
        bool
    };
}
macro_rules! form {
    ($name:ident,$kind:ident,$result:ident,$flags:ty,$hook:ident) => {
        pub(crate) struct $name;
        impl Form for $name {
            type Flags = $flags;
            const CONTRACT: Contract = Contract {
                family: Family::$kind,
                result: Projection::$result,
                property: <$flags as Properties>::CLASS,
                direct: Hook::$hook,
            };
        }
        impl<T: $kind> Allows<T> for $name {
            type Out = output!($result, T);
        }
    };
}
form!(Wrapping, Integer, Same, Wrap, NoWrap);
form!(Division, Integer, Same, Exact, Exact);
form!(BitOr, Integer, Same, Disjoint, Plain);
form!(Simple, Integer, Same, NoneSet, Plain);
form!(Floating, Float, Same, Fast, FastMath);
form!(IntTest, Integer, Predicate, Sign, Cmp);
form!(FloatTest, Float, Predicate, Fast, Cmp);
