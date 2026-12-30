"""Rust 1.96 type controls, each paired with a compiling near-neighbor."""
from pathlib import Path
import subprocess as sp
import os,json,sys
os.chdir(Path(__file__).parent)
target=Path("target").resolve()
os.environ["CARGO_TARGET_DIR"]=str(target)
print(sp.check_output(["rustc","+1.96.0","--version"],text=True).strip(),flush=True)
cargo=["cargo","+1.96.0"]
sp.run(cargo+["build","--locked","--lib","--quiet"],check=True)
sp.run(cargo+["run","--locked","--quiet","--","0","1","9","1000"],check=True)
work=target/"fixtures"
work.mkdir(exist_ok=True)
rustc=["rustc","+1.96.0","--edition=2024","--crate-type=lib","--emit=metadata",
       "--out-dir",str(work),"-L","dependency="+str(target/"debug/deps"),
       "--extern","owner_probe="+str(target/"debug/libowner_probe.rlib"),"--error-format=json"]
head="""#![forbid(unsafe_code)]
use owner_probe::*;
pub fn make<'f>(guard:Guard<'f>)->Result<(Function<'f,i64>,Open<'f>),std::collections::TryReserveError>{
    Function::new(guard)
}
"""
start="""make_guard!(first); make_guard!(second);
let (mut f,mut a)=make(first)?;
let (mut g,mut b)=make(second)?;
let x=f.arg();let y=g.arg();
"""
def case(code,pre=start):
    return head+'pub fn check()->Result<(),std::collections::TryReserveError>{\n'+pre+code+'\nOk(())\n}\n'
cases=[]
def pair(name,good,bad,code,pre=start):
    cases.append((name,case(good,pre),case(bad,pre),code))
fresh="E0716"
pair("foreign_writer","let _w=a.writer(&mut f);","let _w=a.writer(&mut g);",fresh)
pair("foreign_operand","a.writer(&mut f).int_add(x,x)?;","a.writer(&mut f).int_add(x,y)?;",fresh)
pair("foreign_return","let _=a.returning(&mut f).value(x);","let _=a.returning(&mut f).value(y);",fresh)
pair("foreign_label","let _=a.branch(&mut f).to(local,x);","let _=a.branch(&mut f).to(foreign,x);",fresh,
     start+"let (_,local,_)=f.block::<i64>()?;let (_,foreign,_)=g.block::<i64>()?;")
pair("scope_foreign","a.with_writer(&mut f,|w|w.int_add(x,x))?;","a.with_writer(&mut f,|w|w.int_add(x,y))?;",fresh)
pair("merge_owner_maps","let mut m=std::collections::HashMap::from([(0,a)]);m.insert(1,other);",
     "let mut m=std::collections::HashMap::from([(0,a)]);m.insert(1,b);",fresh,
     start+"let (other,_,_)=f.block::<i64>()?;")
pair("same_guard_twice","let _=make(second)?;","let _=make(first)?;","E0382",
     "make_guard!(first); make_guard!(second);let _=make(first)?;")
pair("mixed_width","a.writer(&mut f).int_add(x,x)?;","a.writer(&mut f).int_add(x,z)?;","E0308",
     start+"let z=f.constant32(3)?;")
pair("non_integer","a.writer(&mut f).int_add(x,x)?;","a.writer(&mut f).int_add(z,z)?;","E0277",
     start+"let z=f.flag(false)?;")
pair("bad_return","let _=a.returning(&mut f).value(x);","let _=a.returning(&mut f).value(z);","E0308",
     start+"let z=f.constant32(12)?;")
pair("bad_branch_argument","let _=a.branch(&mut f).to(dest,z);","let _=a.branch(&mut f).to(dest,x);","E0308",
     start+"let (_,dest,_)=f.block::<i32>()?;let z=f.constant32(0)?;")
pair("reuse_after_ret","let _=a.returning(&mut f).value(x);","let _=a.returning(&mut f).value(x);a.writer(&mut f);","E0382")
pair("reuse_after_branch","let _=a.branch(&mut f).to(dest,x);","let _=a.branch(&mut f).to(dest,x);a.writer(&mut f);","E0382",
     start+"let (_,dest,_)=f.block::<i64>()?;")
pair("reopen_label","q.writer(&mut f);","dest.writer(&mut f);","E0599",start+"let (mut q,dest,_)=f.block::<i64>()?;")
pair("arithmetic_cannot_ret","a.writer(&mut f).int_add(x,x)?;","a.writer(&mut f).value(x);","E0599")
pair("two_loans","let mut l=a.writer(&mut f);l.int_add(x,x)?;let mut r=q.writer(&mut f);r.int_add(x,x)?;",
     "let mut l=a.writer(&mut f);let mut r=q.writer(&mut f);l.int_add(x,x)?;r.int_add(x,x)?;","E0499",
     start+"let (mut q,_,_)=f.block::<i64>()?;")
pair("live_read","let r=f.events();let _n=r.len();a.writer(&mut f).int_add(x,x)?;",
     "let r=f.events();a.writer(&mut f).int_add(x,x)?;let _n=r.len();","E0502")
pair("loop_guards","for _ in 0..2 {make_guard!(k);let _=make(k)?;}",
     "let mut retained=Vec::new();for _ in 0..2 {make_guard!(k);retained.push(make(k)?);}drop(retained);",fresh,"")
pair("one_vec","let mut all=vec![a];all.push(q);","let mut all=vec![a];all.push(b);",fresh,
     start+"let (q,_,_)=f.block::<i64>()?;")
pair("escape_inner_guard","{make_guard!(k);let _=make(k)?;}",
     "let lifted;{make_guard!(k);lifted=make(k)?;}drop(lifted);",fresh,"")
pair("erase_scope","let _id=a.with_writer(&mut f,|w|w.int_add(x,x))?;",
     "let _writer=a.with_writer(&mut f,|w|w);","lifetime may not live long enough")
cases.append(("self_minted_factory",head,head+"""
pub fn unbounded<'x>() -> Result<(Function<'x,i64>,Open<'x>),std::collections::TryReserveError>{
    make_guard!(local);make(local)
}
""","E0515"))
failures=[]
for name,yes,no,expected in cases:
    for side,source in (("accepted",yes),("refused",no)):
        path=work/(name+"_"+side+".rs")
        path.write_text(source)
        result=sp.run(rustc+[str(path)],capture_output=True,text=True)
        messages=[json.loads(line) for line in result.stderr.splitlines() if line.startswith('{')]
        errs=[e for e in messages if e["level"]=="error" and e.get("spans")]
        reasons=[(e.get("code") or {}).get("code") or e["message"] for e in errs]
        path.with_suffix(".diagnostic").write_text("".join(e.get("rendered","") for e in errs))
        if (side=="accepted" and result.returncode!=0) or (side=="refused" and (result.returncode!=1 or not reasons or any(r!=expected for r in reasons))):
            failures.append((name,side,expected,reasons))
            print("REVIEW",name,side,expected,reasons,flush=True)
    if not any(f[0]==name for f in failures): print("PASS",name,"paired rejection",expected)
if failures: sys.exit("Unexpected diagnostic(s). Inspect target/fixtures.")
print("PASS",len(cases),"positive/negative pairs")

# Deliberate limit. The source is not available in entry, despite matching function and width.
# Compile only: this is an invalid use a full implementation must disallow.
gap = work / "missing_dominance.rs"
gap.write_text(case("""
let (_later, _target, only_in_later) = f.block::<i64>()?;
a.writer(&mut f).int_add(only_in_later, x)?;
""","make_guard!(k); let (mut f,mut a)=make(k)?; let x=f.arg();"))
sp.run(rustc+[str(gap)],check=True)
print("LIMIT confirmed: a later block's parameter was accepted in entry. Owner equality does not prove availability.")
