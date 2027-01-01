//! External host probes. The diagnostic allocator is confined to this binary.
#![forbid(unsafe_code)]
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::alloc::System;
use std::hint::black_box as keep;
use surface::*;
#[global_allocator]
static COUNTER: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;
fn measure<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let r = Region::new(COUNTER);
    let value = f();
    let delta = r.change();
    println!(
        "{what} alloc={} realloc={} free={} bytes={}",
        delta.allocations, delta.reallocations, delta.deallocations, delta.bytes_allocated
    );
    value
}
fn size<T>(what: &str) {
    println!("{what} size={} align={}", size_of::<T>(), align_of::<T>())
}
fn main() -> Result<(), Error> {
    size::<Ptr<i64>>("Ptr schema");
    size::<Field<u8, 0>>("selector marker");
    size::<Pointer<Opaque, ()>>("opaque");
    size::<Pointer<I<64>, ()>>("typed");
    size::<PointerId<I<64>, 0>>("typed ID");
    size::<IntAccess<(), 0>>("dynamic interpretation");
    size::<IntValue<I<64>, ()>>("static int");
    size::<IntValue<Same<'static>, ()>>("dynamic exact");
    size::<PartialVector<I<32>, ()>>("partial vector");
    size::<Pair<()>>("width pair");
    size::<Emitter<'static, ()>>("reborrow target");
    size::<Block<'static, fn() -> i32, ()>>("block");
    size::<Arguments<()>>("runtime collector");
    for n in [1, 512] {
        let mut m = Module::new()?;
        m.scope(|mut owner| {
            let mut e = owner.fresh::<fn(Ptr, i64, i64) -> i64>().entry();
            let (p, x, y) = e.params();
            let t = measure("reinterpret+id", || keep(keep(p).interpret::<i64>().id()));
            let _ = measure("admit pointer", || e.admit_pointer(keep(t)))?;
            let _ = measure("constant sum", || keep(e.int_add(keep(3i32), keep(4u32))));
            let a = e.zext_to(x, keep(137))?;
            let b = e.zext_to(y, keep(137))?;
            let pair = measure("width admission", || e.match_width(a, b))?;
            let result = pair.with(|x, y| {
                let mut v = x;
                measure("emit transcript", || {
                    for _ in 0..n {
                        v = e.int_add(v, y)
                    }
                });
                e.back_to_i64(v)
            });
            measure("runtime collector", || {
                let mut args = e.arguments();
                args.push(p);
                args.push(x);
                keep(args);
            });
            e.ret(result);
            Ok::<_, Error>(())
        })?;
        let (_, lines, checks) = m.counts();
        assert_eq!((lines, checks), (n + 4, 4));
        println!("rounds={n} lines={lines} admissions={checks}");
    }
    Ok(())
}
