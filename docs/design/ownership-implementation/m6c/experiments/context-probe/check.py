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
build = base / "target"
build.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=build) as output:
    dest = Path(output)
    lib = dest / "libcontext_probe.rlib"
    sp.run(rustc + ["-Dwarnings", "--crate-name", "context_probe", "--crate-type=lib",
                   base / "src/lib.rs", "-o", lib], check=True)
    caller = rustc + ["--extern", f"context_probe={lib}"]
    for file in ("src/main.rs", "src/bin/names.rs", "weak.rs"):
        sp.run(caller + ["-Dwarnings", base / file, "-o", dest / "run"], check=True)
        sp.run([dest / "run"], check=True)
    for name, setup, good, bad, error in cases:
        for valid, body in [(True, good), (False, bad)]:
            source = start + setup + "\n" + body + ";\n}\n"
            p = sp.run(caller + ["--emit=metadata", "--out-dir", dest, "-"],
                       input=source, text=True, capture_output=True)
            if (p.returncode == 0) != valid or (not valid and error not in p.stderr):
                raise SystemExit(f"{name} valid={valid} unexpected outcome {p.stderr}")
        print("PASS", name, error)
