//! Select the signature in Rust, keep the same module on every path.
#![forbid(unsafe_code)]
use emission::*;
use llvmkit_ir::FunctionSignature;

fn return_value<'v, C, S: FunctionSignature>(b: Block<'v, C, S>, v: Value<'v, S::Ret>) -> C
where
    S::Ret: Shape,
{
    b.ret(v)
}
fn twice<'v, C, S>(b: &mut Block<'v, C, S>, x: Int<'v>) -> Int<'v> {
    b.int_mul(x, 2i64)
}
enum Item {
    Sum,
    Negate,
    Consume,
}
fn build_function(module: ModuleBuilder<'_>, d: Declaration, item: Item) -> ModuleBuilder<'_> {
    match item {
        Item::Sum => {
            make_guard!(identity);
            let function = module.add_function(d.typed::<fn(i64, i64) -> i64>(), identity);
            let mut entry = function.append_block();
            let (x, y) = entry.params();
            let sum = entry.int_add(x, y);
            return_value(entry, sum)
        }
        Item::Negate => module.define(d.typed::<fn(f64) -> f64>(), |f| {
            let mut fp = f.append_block();
            let (x,) = fp.params();
            let opposite = fp.fneg(x);
            return_value(fp, opposite)
        }),
        Item::Consume => module.define(d.typed::<fn(i64)>(), |f| {
            let mut sink = f.append_block();
            let (x,) = sink.params();
            let offset = sink.alloca::<i64>();
            let result = twice(&mut sink, x);
            sink.store(result, offset);
            sink.ret_void()
        }),
    }
}
fn main() {
    let mut storage = Storage::default();
    let mut module = storage.module().unwrap();
    let n = std::env::args()
        .nth(1)
        .map_or(6, |s| s.parse::<u32>().unwrap());
    for i in 0..n {
        let item = match i % 3 {
            0 => Item::Sum,
            1 => Item::Negate,
            _ => Item::Consume,
        };
        module = build_function(module, Declaration(i), item);
    }
    let ir = module.ir();
    assert_eq!(ir.matches("define ").count(), n as usize);
    if n >= 3 {
        assert!(ir.contains("define i64 @f0_0(i64 %x, i64 %y)"));
        assert!(ir.contains("ret double %v0") && ir.contains("ret void"));
    }
    println!("; case mixed\n{ir}");
}
