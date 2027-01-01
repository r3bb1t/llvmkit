//! A dynamic argument list for a restricted source ABI. Shape admission only.
//! Neither an availability proof nor a way to emit or edit IR.
use llvmkit_ir::{IntDyn, IntValue, ModuleBrand, ModuleView, PointerValue, SpaceDyn};

pub type Number<'m, B> = IntValue<'m, IntDyn, B>;
pub type Address<'m, B> = PointerValue<'m, SpaceDyn, B>;

/// A runtime list from a language with integer and address parameters.
pub enum Formal<'m, B: ModuleBrand> {
    Integer(Number<'m, B>),
    Address(Address<'m, B>),
}

/// The provider may refuse or get the dynamic shape wrong. No untyped return.
pub trait Arguments<'m, B: ModuleBrand> {
    fn arity(&self) -> usize;
    fn integer(&self, ordinal: usize) -> Option<Number<'m, B>>;
    fn address(&self, ordinal: usize) -> Option<Address<'m, B>>;
}

#[derive(Debug, PartialEq)]
pub enum Refusal {
    Arity,
    Category(usize),
    Owner(usize),
    Shape(usize),
}

struct Parameter<T>(T);
struct Actual<T>(T);
/// Evidence about this fixed pair. Projecting one side does not transfer the relation.
pub struct Binding<T> {
    formal: Parameter<T>,
    incoming: Actual<T>,
}
impl<T: Copy> Binding<T> {
    pub fn formal(&self) -> T {
        self.formal.0
    }
    pub fn incoming(&self) -> T {
        self.incoming.0
    }
}
enum Row<'m, B: ModuleBrand> {
    Integer(Binding<Number<'m, B>>),
    Address(Binding<Address<'m, B>>),
}
/// Read-only traversal. There is no API accepting this trait as authority.
pub trait Inputs<'m, B: ModuleBrand> {
    fn visit<V: Visitor<'m, B>>(&self, v: &mut V);
}

/// One structural walk. Internally, registration and observation can implement this interface.
pub trait Visitor<'m, B: ModuleBrand> {
    fn integer(&mut self, ordinal: usize, pair: &Binding<Number<'m, B>>);
    fn address(&mut self, ordinal: usize, pair: &Binding<Address<'m, B>>);
}
// The return type hides Vec mutation even from another function in this module.
fn checked<'m, B: ModuleBrand, S: Arguments<'m, B>>(
    owner: ModuleView<'m, B>,
    formals: &[Formal<'m, B>],
    source: &S,
) -> Result<impl AsRef<[Row<'m, B>]> + use<'m, B, S>, Refusal> {
    if source.arity() != formals.len() {
        return Err(Refusal::Arity);
    }
    let mut rows = Vec::with_capacity(formals.len());
    for (i, formal) in formals.iter().enumerate() {
        let row = match *formal {
            Formal::Integer(x) => {
                let y = source.integer(i).ok_or(Refusal::Category(i))?;
                if x.module().id() != owner.id() || y.module().id() != owner.id() {
                    return Err(Refusal::Owner(i));
                }
                if x.ty().bit_width() != y.ty().bit_width() {
                    return Err(Refusal::Shape(i));
                }
                Row::Integer(Binding {
                    formal: Parameter(x),
                    incoming: Actual(y),
                })
            }
            Formal::Address(x) => {
                let y = source.address(i).ok_or(Refusal::Category(i))?;
                if x.module().id() != owner.id() || y.module().id() != owner.id() {
                    return Err(Refusal::Owner(i));
                }
                if x.ty().address_space() != y.ty().address_space() {
                    return Err(Refusal::Shape(i));
                }
                Row::Address(Binding {
                    formal: Parameter(x),
                    incoming: Actual(y),
                })
            }
        };
        rows.push(row);
    }
    Ok(rows)
}

pub fn bind<'m, B: ModuleBrand, S: Arguments<'m, B>>(
    owner: ModuleView<'m, B>,
    formals: &[Formal<'m, B>],
    source: &S,
) -> Result<impl Inputs<'m, B> + use<'m, B, S>, Refusal> {
    let admitted = checked(owner, formals, source)?;
    struct List<R>(R);
    impl<'m, B: ModuleBrand, R: AsRef<[Row<'m, B>]>> Inputs<'m, B> for List<R> {
        fn visit<V: Visitor<'m, B>>(&self, v: &mut V) {
            for (i, row) in self.0.as_ref().iter().enumerate() {
                match row {
                    Row::Integer(pair) => v.integer(i, pair),
                    Row::Address(pair) => v.address(i, pair),
                }
            }
        }
    }
    Ok(List(admitted))
}
