//! A frontend owns declaration choices. Validate independent facts only once.
#![forbid(unsafe_code)]
use surface::*;

#[derive(IrStruct)]
pub struct Row {
    pub key: i32,
    pub value: i64,
}
// Alternative to the derive's Row::VALUE. This one has a concrete source span.
impl Row {
    const PAYLOAD: Field<Self, 1> = Field::new();
}

type Word<P> = IntValue<I<64>, P>;
fn add_literal<P>(out: &mut Emitter<'_, P>, x: Word<P>, y: i64) -> Word<P> {
    out.int_add(x, y)
}
enum Abi {
    Word,
    Record,
    Dynamic(Extension),
}
fn generate<R>(m: &mut Bound<'_, R>, name: &str, abi: Abi) -> Result<(), Error> {
    match abi {
        Abi::Word => {
            let mut b = m.add_function::<fn(i64) -> i64>(name)?.entry();
            let (x,) = b.params();
            let y = add_literal(&mut b, x, -4);
            b.ret(y);
        }
        Abi::Record => {
            let mut b = m.add_function::<fn(Ptr<Row>) -> i64>(name)?.entry();
            let (row,) = b.params();
            let source = b.field_gep(row, Row::PAYLOAD);
            let derived = b.field_gep(row, Row::VALUE);
            let value = b.load(source);
            let again = b.load(derived);
            let sum = b.int_add(value, again);
            b.ret(sum);
        }
        Abi::Dynamic(plan) => {
            let mut b = m.add_function::<fn(i64, i64) -> i64>(name)?.entry();
            let (x, y) = b.params();
            let out = plan.with(|width| {
                let x = b.extend(x, width);
                let y = b.extend(y, width);
                let mut reg = b.initialized(x);
                for _ in 0..2 {
                    let sum = b.int_add(reg.read(), y);
                    reg.assign(sum);
                }
                b.back_to_i64(reg.read())
            });
            b.ret(out);
        }
    }
    Ok(())
}
fn compile(input: &str) -> Result<Module, Error> {
    let mut m = Module::new()?;
    {
        bind_module!(bound = &mut m);
        for line in input.lines() {
            let (name, spec) = line.split_once(' ').ok_or(Error::Signature)?;
            let abi = match spec {
                "word" => Abi::Word,
                "row" => Abi::Record,
                s => {
                    let width = s.parse().map_err(|_| Error::Width)?;
                    Abi::Dynamic(Extension::from_i64(width)?)
                }
            };
            generate(&mut bound, name, abi)?;
        }
    }
    Ok(m)
}
fn main() -> Result<(), Error> {
    assert!(matches!(compile("one 64"), Err(Error::Width)));
    assert!(matches!(
        compile("one word\none row"),
        Err(Error::Collision)
    ));
    let mut control = Module::new()?;
    assert_eq!(
        control.scope(|mut m| {
            let mut b = m.fresh::<fn(i64, i64) -> i64>().entry();
            let (x, y) = b.params();
            let a = b.zext_to(x, 137)?;
            let c = b.zext_to(y, 139)?;
            b.match_width(a, c).map(|_| ())
        }),
        Err(Error::Unequal)
    );
    assert_eq!(control.ir(), Err(Error::Incomplete));
    assert_eq!(control.counts(), (1, 2, 3));
    control.scope(|mut m| {
        let b = m.fresh::<fn(i8) -> i8>().entry();
        let (small,) = b.params();
        assert!(matches!(small.unsigned_like(256), Err(Error::Overflow)));
        b.ret(small);
    });
    let text = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "adjust word\nread row\nweighted 137".to_owned());
    let owner = compile(&text)?;
    assert_eq!(owner.counts().2, 0);
    print!("{}", owner.ir()?);
    Ok(())
}
