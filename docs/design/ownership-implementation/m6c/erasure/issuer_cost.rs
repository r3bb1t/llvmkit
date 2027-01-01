//! Compile over the same model. No changes to the measured functions.
#![forbid(unsafe_code)]
mod arena;
mod op;
use arena::{Graph, Id, Inserted, Local, Writer};
use op::{Add, Bits, Pair, Runtime, Scalable};
use std::mem::size_of;

// Keep the private Rust functions observable for direct inspection.
#[inline(never)]
fn project<'g>(x: &Inserted<'g, Add<'g, Bits<8>>>) -> Id<Bits<8>> {
    x.value().save()
}

#[inline(never)]
fn admit<'g>(x: Local<'g, Runtime>, y: Local<'g, Runtime>) -> bool {
    Pair::admit(x, y).is_ok()
}

#[inline(never)]
fn step<'g>(w: &mut Writer<'_, 'g>, p: &mut Pair<'g, Runtime>) {
    p.advance(w);
}

fn main() {
    use std::hint::black_box;
    type ByteAdd<'g> = Inserted<'g, Add<'g, Bits<8>>>;
    let projected: for<'g> fn(&ByteAdd<'g>) -> Id<Bits<8>> = project;
    let admitted: for<'g> fn(Local<'g, Runtime>, Local<'g, Runtime>) -> bool = admit;
    let advanced: for<'g> fn(&mut Writer<'_, 'g>, &mut Pair<'g, Runtime>) = step;
    black_box((projected, admitted, advanced));
    println!(
        "graph={} instruction={} id8={} id_dyn={} id_vector={} local={} inserted={} pair={}",
        size_of::<Graph>(),
        size_of::<arena::Instruction>(),
        size_of::<Id<Bits<8>>>(),
        size_of::<Id<Runtime>>(),
        size_of::<Id<Scalable<Runtime>>>(),
        size_of::<Local<'static, Bits<8>>>(),
        size_of::<Inserted<'static, Add<'static, Bits<8>>>>(),
        size_of::<Pair<'static, Runtime>>()
    );
}
