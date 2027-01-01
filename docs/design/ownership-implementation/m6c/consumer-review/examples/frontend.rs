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
    Dynamic(u32, u32),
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
        Abi::Dynamic(w1, w2) => {
            let mut b = m.add_function::<fn(i64, i64) -> i64>(name)?.entry();
            let (x, y) = b.params();
            let left = b.zext_to(x, w1)?;
            let right = b.zext_to(y, w2)?;
            let pair = b.match_width(left, right)?;
            let out = pair.with(|x, y| {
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
                    Abi::Dynamic(width, width)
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
        control.scope(|mut m| generate(&mut m, "mix", Abi::Dynamic(137, 139))),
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
    print!("{}", owner.ir()?);
    Ok(())
}
