"""Run the standalone ownership experiment and paired caller controls."""
from pathlib import Path
import subprocess as sp
import sys
import tempfile

base = Path(__file__).resolve().parent
version = sys.argv[1]
rustc = ["rustc", "+" + version, "--edition=2024"]
sp.run(rustc + ["--version"], check=True)

start = """#![forbid(unsafe_code)]
use context_probe::*;
enum Lift {}
enum Rebuild {}
fn main() {
    let (mut a, mut b) = (Graph::new().unwrap(), Graph::new().unwrap());
    let mut left = BuilderContext::<Lift>::acquire().unwrap();
    let mut right = BuilderContext::<Rebuild>::acquire().unwrap();
    let mut map = a.values::<u32>();
    let mut w = a.entry(&mut left);
    let x = w.arg();
"""
active = """    let mut v = b.entry(&mut right);
    let y = v.arg();
"""
cases = [
    ("named_mix", active, 'v.int_add_named(y,y,"sum")',
     'v.int_add_named(y,x,"sum")', "E0308"),
    ("named_scoped_mix", active, 'v.with_position(|s| s.int_mul_named(y,y,"mul"))',
     'v.with_position(|s| s.int_mul_named(x,y,"mul"))', "E0308"),
    ("named_nested", "",
     'a.with_entry(|s| {let a=s.arg(); b.with_entry(|t| t.int_add_named(t.arg(),t.arg(),"n").id())})',
     'a.with_entry(|s| {let a=s.arg(); b.with_entry(|t| t.int_add_named(t.arg(),a,"n").id())})', "E0521"),
    ("named_flags", active, 'v.int_add_with_flags_named(y,y,AddFlags::default(),"n")',
     'v.int_add_with_flags_named(x,y,AddFlags::default(),"n")', "E0308"),
    ("named_id", "", 'w.int_add_named(x,x,"sum")',
     'w.int_add_named(x,x.id(),"sum")', "E0308"),
    ("named_void", "", 'w.call_named(TRANSFORM,x,"result")',
     'w.call_named(LOG,x,"result")', "E0308"),
    ("scoped_void", "", 'a.with_entry(|b| b.call(LOG,b.arg()))',
     'a.with_entry(|b| { b.call_named(LOG,b.arg(),"bad"); })', "E0308"),
    ("use_void", "", 'let y=w.call(TRANSFORM,x); w.int_add(x,y)',
     'let y=w.call(LOG,x); w.int_add(x,y)', "E0308"),
    ("trailing_name", "", 'w.int_add_named(x,x,"sum")',
     'w.int_add(x,x,"sum")', "E0061"),
    ("mix", active, "v.int_add(y,y)", "v.int_add(y,x)", "E0308"),
    ("helper", active, "v.with_position(|s| s.int_add(y,y))",
     "v.with_position(|s| s.int_add(x,y))", "E0308"),
    ("swap", active, "std::mem::swap(&mut a,&mut b)",
     "std::mem::swap(&mut w,&mut v)", "E0308"),
    ("reuse_context", "", "let v=b.entry(&mut right); w.int_add(x,x)",
     "let v=b.entry(&mut left); w.int_add(x,x)", "E0499"),
    ("reuse_module", "", "let v=b.entry(&mut right); w.int_add(x,x)",
     "let v=a.entry(&mut right); w.int_add(x,x)", "E0499"),
    ("reuse_value", "let mut v=a.entry(&mut left); let y=v.arg();",
     "v.int_add(y,y)", "v.int_add(y,x)", "E0499"),
    ("forgotten_writer", "std::mem::forget(w); let mut v=b.entry(&mut left); let y=v.arg();",
     "v.int_add(y,y)", "v.int_add(y,x)", "E0499"),
    ("release", """drop(w); drop(left);
     let mut next=BuilderContext::<Lift>::acquire().unwrap();
     let mut v=b.entry(&mut next); let y=v.arg();""",
     "v.int_add(y,y)", "v.int_add(y,x)", "E0505"),
    ("foreign_store", active+"let mut vars=w.bind(&mut map).unwrap();",
     "vars.set(0,x)", "vars.set(0,y)", "E0308"),
    ("bound_twice", "let mut vars=w.bind(&mut map).unwrap();",
     "vars.set(0,x)",
     "let s=w.bind(&mut map); vars.set(0,x)", "E0499"),
    ("nested", "", "a.with_entry(|s| {let a=s.arg(); b.with_entry(|t| t.int_add(t.arg(),t.arg()).id())})",
     "a.with_entry(|s| {let a=s.arg(); b.with_entry(|t| t.int_add(t.arg(),a).id())})", "E0521"),
    ("escape", "", "let x=a.with_entry(|s|s.arg().id())",
     "let x=a.with_entry(|s|s.arg())", "lifetime may not live long enough"),
    ("raw", "", "w.int_add(x,x)", "w.int_add(x,x.id())", "E0308"),
    ("variance", "", "fn convert(x:BuilderContext<fn(&())>)->BuilderContext<fn(&())>{x}",
     "fn convert(x:BuilderContext<fn(&())>)->BuilderContext<fn(&'static ())>{x}", "E0308"),
]
worker_start = """#![forbid(unsafe_code)]
use context_probe::*;
fn main() {
    let (mut a, mut b) = (Graph::new().unwrap(), Graph::new().unwrap());
    let mut context = WorkerContext::try_current().unwrap();
"""
one = """let first=a.entry_in(&mut context);
    let x=first.arg();
"""
two = """let (mut l,mut r)=context.split();
    let mut first=a.entry_in(&mut l);
    let mut second=b.entry_in(&mut r);
    let x=first.arg();
    let y=second.arg();
"""

# Keeping just the context thread-local is insufficient. A worker can obtain a
# long-lived borrow of its own context and graph with Box::leak in safe Rust.
cross_thread = """let prior=b.with_entry(|w| w.arg().id());
    std::thread::scope(|s| {
    s.spawn(move || {
        let c=Box::leak(Box::new(WorkerContext::try_current().unwrap()));
        let graph=Box::leak(Box::new(b));
        let mut block=graph.entry_in(c);
        let y=block.arg();
        assert_eq!(y.id(), prior);
        assert_ne!(y.id(), x.id());
        block.int_add(y,x);
    }).join().unwrap();
})"""
cross_id = """let id=x.id();
    std::thread::scope(|s| {
        s.spawn(move || {
            let mut c=WorkerContext::try_current().unwrap();
            let block=b.entry_in(&mut c);
            assert!(matches!(block.admit(id),Err(Lookup::Foreign)));
        }).join().unwrap();
    })"""
def nested_worker(operand, split=False):
    child = "let (mut l,_)=c.split(); let c=&mut l;" if split else ""
    return """WorkerContext::scope(|c| {
    %s
    let w=a.entry_in(c);
    let x=w.arg();
    WorkerContext::scope(|c| {
        %s
        let mut v=b.entry_in(c);
        let y=v.arg();
        v.int_add(%s,y).id()
    })
})""" % (child, child, operand)


workers = [
    ("split_mix", two, "second.int_add(y,y)", "second.int_add(x,y)", "E0308"),
    ("split_helper", two, "second.with_position(|w| w.int_add_named(y,y,\"n\"))",
     "second.with_position(|w| w.int_add_named(x,y,\"n\"))", "E0308"),
    ("split_swap", two, "std::mem::swap(&mut a,&mut b)",
     "std::mem::swap(&mut first,&mut second)", "E0308"),
    ("split_again", two, "let _=context.split()",
     "let _=context.split(); first.int_add(x,x)", "E0499"),
    ("split_parent", two, "let _=b.entry_in(&mut context)",
     "let _=b.entry_in(&mut context); first.int_add(x,x)", "E0499"),
    ("split_map", "let mut map=a.values::<u8>();"+two+"let mut vars=first.bind(&mut map).unwrap();",
     "vars.set(0,x)", "vars.set(0,y)", "E0308"),
    ("reuse_root", one+"let mut v=b.entry_in(&mut context); let y=v.arg();",
     "v.int_add(y,y)", "v.int_add(y,x)", "E0499"),
    ("reclaim_root", one+"drop(context); let mut next=WorkerContext::try_current().unwrap();"
     "let mut v=b.entry_in(&mut next); let y=v.arg();", "v.int_add(y,y)", "v.int_add(y,x)", "E0505"),
    ("worker_scope", "", nested_worker("y"), nested_worker("x"), "E0521"),
    ("worker_scope_escape", "", "let saved=WorkerContext::scope(|c|a.entry_in(c).arg().id())",
     "let saved=WorkerContext::scope(|c|a.entry_in(c).arg())", "lifetime may not live long enough"),
    ("worker_scope_split", "", nested_worker("y", True), nested_worker("x", True), "E0521"),
    ("worker_send", one, cross_id, cross_thread, "E0277"),
]
for kind in ("Send", "Sync"):
    for ty in ("WorkerContext<'static>", "Int<'_, WorkerContext<'static>, i64>",
               "BlockBuilder<'_, WorkerContext<'static>>", "BoundValues<'_, '_, WorkerContext<'static>, u8>",
               "Int<'_, WorkerContext<'static, Left<'_,CurrentThread>>, i64>"):
        workers.append((kind+" "+ty, "fn need<T:"+kind+">(){}",
                        "need::<Id<i64>>()", "need::<"+ty+">()", "E0277"))

build = base / "target"
build.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=build) as output:
    dest = Path(output)
    lib = dest / "libcontext_probe.rlib"
    sp.run(rustc + ["-Dwarnings", "--crate-name", "context_probe", "--crate-type=lib",
                   base / "src/lib.rs", "-o", lib], check=True)
    caller = rustc + ["--extern", f"context_probe={lib}"]
    for file in ("src/main.rs", "src/bin/names.rs", "src/bin/workers.rs", "weak.rs"):
        sp.run(caller + ["-Dwarnings", base / file, "-o", dest / "run"], check=True)
        sp.run([dest / "run"], check=True)
    for prefix, (name, setup, good, bad, error) in [
        *((start, row) for row in cases),
        *((worker_start, row) for row in workers),
    ]:
        for valid, body in [(True, good), (False, bad)]:
            source = prefix + setup + "\n" + body + ";\n}\n"
            p = sp.run(caller + ["--emit=metadata", "--out-dir", dest, "-"],
                       input=source, text=True, capture_output=True)
            if (p.returncode == 0) != valid or (not valid and error not in p.stderr):
                raise SystemExit(f"{name} valid={valid} unexpected outcome {p.stderr}")
        print("PASS", name, error)

    # Recompile the same library in memory with one protection removed.
    # Check that the corresponding invalid caller runs against the weaker model.
    src = (base / "src/lib.rs").read_text()
    worker = (base / "src/worker.rs").read_text()
    plain = """let mut other=WorkerContext::try_current().unwrap();
    let mut second=b.entry_in(&mut other);
    let y=second.arg();
    assert_ne!(x.id(), y.id());
    second.int_add(x,y)"""
    for name, old, new, body in [
        ("sendable_proof", "PhantomData<(K, Exact<(&'p (), K)>)>", "Exact<(&'p (), K)>", cross_thread),
        ("unrestricted_roots", "bit.replace(true)", "bit.replace(false)", plain),
    ]:
        model = src.replace("mod worker;", "mod worker {\n"+worker+"\n}")
        assert model.count(old) == 1
        sp.run(rustc + ["-Dwarnings", "--crate-name", "context_probe", "--crate-type=lib", "-", "-o", lib],
               cwd=base / "src", input=model.replace(old, new), text=True, check=True)
        sp.run(caller + ["-Dwarnings", "-", "-o", dest / "run"], check=True,
               input=worker_start + one + body + ";\n}\n", text=True)
        sp.run([dest / "run"], check=True)
        print("COUNTEREXAMPLE", name, "accepted a foreign operand")
