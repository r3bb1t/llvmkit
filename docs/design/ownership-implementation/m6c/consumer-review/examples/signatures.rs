#![forbid(unsafe_code)]
use surface::*;
// A named view of a 17-argument wire signature. No new LLVM aggregate.
type Packet = Routine<Run<Ptr, 1, Run<u64, 15, Run<i32, 1>>>, i32>;
struct PacketArgs<P> {
    callback: Pointer<Opaque, P>,
    counters: [IntValue<I<64>, P>; 15],
    version: IntValue<I<32>, P>,
}
fn unpack<P>(args: <Packet as Signature>::Params<P>) -> PacketArgs<P> {
    let ([callback], (counters, ([version], ()))) = args;
    PacketArgs {
        callback,
        counters,
        version,
    }
}
fn main() -> Result<(), Error> {
    let mut m = Module::new()?;
    {
        bind_module!(o = &mut m);
        let target = o.declare::<Packet>("packet")?;
        let mut b = o.define(&target)?.entry();
        let args = unpack(b.params());
        let PacketArgs {
            callback,
            counters,
            version,
        } = args;
        let _ = callback;
        let mut x = version;
        for value in counters {
            let low = b.trunc::<i32>(value);
            x = b.int_add(x, low);
        }
        b.ret(x);
        let mut b = o.add_function::<Packet>("forward")?.entry();
        let callee = b.bind_callee(&target)?;
        let args = b.params();
        let result = b.call(&callee, args);
        b.ret(result);
        let mut b = o.add_function::<fn(Ptr, i32, i64) -> i32>("tail")?.entry();
        let (p, a, v) = b.params();
        let call = b.variadic(p, a).arg(v).arg(p);
        let out = if std::env::args().nth(1).is_some() {
            b.plain(call)
        } else {
            b.emit_call(call.review_bundle((a, v)))
        };
        b.ret(out);
        let mut b = o
            .add_function::<fn(Ptr, i32, i64) -> i32>("runtime")?
            .entry();
        let (p, a, v) = b.params();
        let mut args = b.arguments();
        args.push(a);
        args.push(v);
        let wrong = [Param::Integer(64), Param::Integer(64)];
        assert!(matches!(
            b.call_runtime(p, &wrong, &args),
            Err(Error::Signature)
        ));
        let discovered = [Param::Integer(32), Param::Integer(64)];
        let value = b.call_runtime(p, &discovered, &args)?;
        b.ret(value);
    }
    print!("{}", m.ir()?);
    Ok(())
}
