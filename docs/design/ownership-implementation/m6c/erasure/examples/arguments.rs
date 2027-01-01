//! Runtime argument admission on typed production views. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{DynBrand, IrResult, Linkage, Module, ModuleBrand, Ptr};
use precision::arguments::{
    Address, Arguments, Binding, Formal, Inputs, Number, Refusal, Visitor, bind,
};

// This lowering repeats an integer and an address in alternating positions.
// A dynamic source list may supply a different family or shape than expected.
struct Values<'m, B: ModuleBrand> {
    n: usize,
    x: Number<'m, B>,
    p: Address<'m, B>,
}
impl<'m, B: ModuleBrand> Arguments<'m, B> for Values<'m, B> {
    fn arity(&self) -> usize {
        self.n
    }
    fn integer(&self, i: usize) -> Option<Number<'m, B>> {
        i.is_multiple_of(2).then_some(self.x)
    }
    fn address(&self, i: usize) -> Option<Address<'m, B>> {
        (!i.is_multiple_of(2)).then_some(self.p)
    }
}

// Both projections consume the same authoritative walk.
#[derive(Default)]
struct Count {
    ints: usize,
    addresses: usize,
}
impl<'m, B: ModuleBrand> Visitor<'m, B> for Count {
    fn integer(&mut self, _: usize, _: &Binding<Number<'m, B>>) {
        self.ints += 1;
    }
    fn address(&mut self, _: usize, _: &Binding<Address<'m, B>>) {
        self.addresses += 1;
    }
}
struct Observe<'m>(Vec<usize>, Number<'m, DynBrand>, Address<'m, DynBrand>);
impl<'m> Visitor<'m, DynBrand> for Observe<'m> {
    fn integer(&mut self, i: usize, pair: &Binding<Number<'m, DynBrand>>) {
        self.0.push(i);
        assert_eq!(pair.formal().ty().bit_width(), 32);
        assert_eq!(pair.incoming().id(), self.1.id());
    }
    fn address(&mut self, i: usize, pair: &Binding<Address<'m, DynBrand>>) {
        self.0.push(i);
        assert_eq!(pair.incoming().id(), self.2.id());
    }
}
fn main() -> IrResult<()> {
    let mut module = Module::dynamic("group")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32, Ptr, i64, Ptr<1>), _>("formals", Linkage::External)?;
    let (a, p, wide, other) = ir.resolve(f)?.params();
    let mut source = Values {
        n: 0,
        x: a.as_dyn(),
        p: p.as_dyn(),
    };
    for n in [0, 1, 3, 7] {
        let fields: Vec<_> = (0..n)
            .flat_map(|_| [Formal::Integer(a.as_dyn()), Formal::Address(p.as_dyn())])
            .collect();
        source.n = fields.len();
        let packet = bind(ir.as_view(), &fields, &source).unwrap();
        let mut counts = Count::default();
        packet.visit(&mut counts);
        assert_eq!((counts.ints, counts.addresses), (n, n));
        let mut view = Observe(Vec::new(), source.x, source.p);
        packet.visit(&mut view);
        assert!(view.0.into_iter().eq(0..source.n));
    }
    let ok = [Formal::Integer(a.as_dyn()), Formal::Address(p.as_dyn())];
    assert!(matches!(
        bind(ir.as_view(), &ok, &source),
        Err(Refusal::Arity)
    ));
    source.n = 2;
    let reversed = [Formal::Address(p.as_dyn()), Formal::Integer(a.as_dyn())];
    assert!(matches!(
        bind(ir.as_view(), &reversed, &source),
        Err(Refusal::Category(0))
    ));
    source.x = wide.as_dyn();
    assert!(matches!(
        bind(ir.as_view(), &ok, &source),
        Err(Refusal::Shape(0))
    ));
    source.x = a.as_dyn();
    source.p = other.as_dyn();
    assert!(matches!(
        bind(ir.as_view(), &ok, &source),
        Err(Refusal::Shape(1))
    ));
    source.p = p.as_dyn();
    let foreign = Module::dynamic("foreign")?;
    assert!(matches!(
        bind(foreign.as_view(), &ok, &source),
        Err(Refusal::Owner(0))
    ));
    Ok(())
}
