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
    ordinal: usize,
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
enum Row<I, A> {
    Integer(I),
    Address(A),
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

fn integer<'m, B: ModuleBrand>(
    owner: ModuleView<'m, B>,
    i: usize,
    formal: Parameter<Number<'m, B>>,
    incoming: Actual<Number<'m, B>>,
) -> Result<impl Fn() -> Binding<Number<'m, B>>, Refusal> {
    if formal.0.module().id() != owner.id() || incoming.0.module().id() != owner.id() {
        return Err(Refusal::Owner(i));
    }
    if formal.0.ty().bit_width() != incoming.0.ty().bit_width() {
        return Err(Refusal::Shape(i));
    }
    Ok(move || Binding {
        ordinal: i,
        formal: Parameter(formal.0),
        incoming: Actual(incoming.0),
    })
}
fn address<'m, B: ModuleBrand>(
    owner: ModuleView<'m, B>,
    i: usize,
    formal: Parameter<Address<'m, B>>,
    incoming: Actual<Address<'m, B>>,
) -> Result<impl Fn() -> Binding<Address<'m, B>>, Refusal> {
    if formal.0.module().id() != owner.id() || incoming.0.module().id() != owner.id() {
        return Err(Refusal::Owner(i));
    }
    if formal.0.ty().address_space() != incoming.0.ty().address_space() {
        return Err(Refusal::Shape(i));
    }
    Ok(move || Binding {
        ordinal: i,
        formal: Parameter(formal.0),
        incoming: Actual(incoming.0),
    })
}
pub fn bind<'m, B: ModuleBrand, S: Arguments<'m, B>>(
    owner: ModuleView<'m, B>,
    formals: &[Formal<'m, B>],
    source: &S,
) -> Result<impl Inputs<'m, B> + use<'m, B, S>, Refusal> {
    if source.arity() != formals.len() {
        return Err(Refusal::Arity);
    }
    let mut rows = Vec::with_capacity(formals.len());
    for (i, formal) in formals.iter().enumerate() {
        let row = match *formal {
            Formal::Integer(x) => {
                let y = source.integer(i).ok_or(Refusal::Category(i))?;
                Row::Integer(integer(owner, i, Parameter(x), Actual(y))?)
            }
            Formal::Address(x) => {
                let y = source.address(i).ok_or(Refusal::Category(i))?;
                Row::Address(address(owner, i, Parameter(x), Actual(y))?)
            }
        };
        rows.push(row);
    }
    struct List<I, A>(Vec<Row<I, A>>);
    impl<'m, B: ModuleBrand, I: Fn() -> Binding<Number<'m, B>>, A: Fn() -> Binding<Address<'m, B>>>
        Inputs<'m, B> for List<I, A>
    {
        fn visit<V: Visitor<'m, B>>(&self, v: &mut V) {
            for row in &self.0 {
                match row {
                    Row::Integer(pair) => {
                        let pair = pair();
                        v.integer(pair.ordinal, &pair)
                    }
                    Row::Address(pair) => {
                        let pair = pair();
                        v.address(pair.ordinal, &pair)
                    }
                }
            }
        }
    }
    Ok(List(rows))
}
