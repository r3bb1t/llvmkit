"""Reproduce the Rust availability probe with rustup. Each refusal has an accepted neighbor."""
from pathlib import Path
import subprocess as sp
import os,json,sys
os.chdir(Path(__file__).parent)
v=sys.argv[1] if len(sys.argv)>1 else 'stable'
target=Path("target",v).resolve()
os.environ["CARGO_TARGET_DIR"]=str(target)
print(sp.check_output(["rustc","+"+v,"--version"],text=True).strip(),flush=True)
cargo=["cargo","+"+v]
records = sp.check_output(cargo+["build","--locked","--lib","--quiet","--message-format=json"],text=True)
artifacts = {e["target"]["name"]:Path(f) for e in map(json.loads,records.splitlines()) if e["reason"]=="compiler-artifact" for f in e["filenames"] if f.endswith(".rlib")}
sp.run(cargo+["run","--locked","--quiet","--","0","1","9","1000"],check=True)
work=target/"fixtures"
work.mkdir(exist_ok=True)
rustc=["rustc","+"+v,"--edition=2024","--crate-type=lib","--emit=metadata",
       "--out-dir",str(work),"-L","dependency="+str(artifacts["generativity"].parent),
       "--extern","position_probe="+str(artifacts["position_probe"]),"--error-format=json"]
head="""#![forbid(unsafe_code)]
use position_probe::*;
use std::collections::TryReserveError;
pub fn run() -> Result<(),TryReserveError> {
make_guard!(root);
let (mut f,mut entry)=Function::new(root)?;
let (mut a,al,ai)=f.block()?;
let (mut b,bl,bi)=f.block()?;
"""
def unit(text):return head+text+"\nOk(())\n}\n"
pairs=[]
def pair(name,prefix,good,bad,code):
    pairs.append((name,unit(prefix+"\n"+good),unit(prefix+"\n"+bad),code))
a="""let mut w=a.writer(&mut f);
let x=w.arg();
let y=w.int_add(x,x)?;"""
b="let mut other=b.writer(&mut f);"
check="let id=y.id();"
mix="other.int_add(y,y)?;"
admit="let _=other.available(id);"
pair("cross_block",a,check+b+admit,b+mix,"E0499")
pair("explicit_drop",a,check+"drop(w);"+b+admit,"drop(w);"+b+mix,"E0499")
pair("forget_writer",a,check+"std::mem::forget(w);"+b+admit,"std::mem::forget(w);"+b+mix,"E0499")
pair("reopen_same_block",a,check+"let mut other=a.writer(&mut f);"+admit,"let mut other=a.writer(&mut f);"+mix,"E0499")
pair("project_id_too_late",a,check+b+admit,b+check+admit,"E0499")
pair("sibling_return",a,check+"let mut end=b.begin(&mut f);let _=end.body().available(id);",
     "let end=b.begin(&mut f);let _=end.ret(y);","E0499")
pair("sibling_branch",a,check+"let mut end=b.begin(&mut f);let _=end.body().available(id);",
     "let end=b.begin(&mut f);let _=end.branch(al,y);","E0499")
pair("after_consumption","let mut end=a.begin(&mut f);let x=end.body().arg();let _=end.ret(x);",
     "let _=b.writer(&mut f);","let _=end.body().arg();","E0382")
pair("raw_position",a,"let _=w.available(bi);","w.int_add(bi,x)?;","E0308")
pair("raw_operand_id",a,"w.int_add(y,x)?;","w.int_add(y.id(),x)?;","E0308")
pair("raw_return","let mut end=a.begin(&mut f);let x=end.body().arg();","let _=end.ret(x);","let _=end.ret(x.id());","E0308")
pair("raw_branch","let mut end=a.begin(&mut f);let x=end.body().arg();","let _=end.branch(bl,x);","let _=end.branch(bl,x.id());","E0308")
pair("wrong_width","let c=f.literal32(1)?;"+a+"if let Ok(z)=w.available(c){","w.int_add(z,z)?;}","w.int_add(z,y)?;}","E0308")
pair("forge",a,"let _v=x;","let _v=Available{value:bi,point:std::marker::PhantomData};","E0451")
pair("live_reader",a+"let r=w.trace();","let n=r.len(); w.int_add(x,y)?;","w.int_add(x,y)?;let n=r.len();","E0502")
pair("reposition",a,"let id=w.arg();","w.block=0;","E0616")
pair("escape_scoped",a,"let id=w.with_position(|q|q.arg().id());","let v=w.with_position(|q|q.arg());","lifetime may not live long enough")
pair("escape_projection",a,"let id=w.with_value(y,|_,v|v.id());","let v=w.with_value(y,|_,v|v);","lifetime may not live long enough")
pair("scope_mix",a,"w.with_value(y,|q,v|q.int_add(v,v).map(|_|()))?;",
     "w.with_position(|q|q.int_add(y,y).map(|_|()))?;","E0597 E0521")
pair("two_live_owners",a+"make_guard!(other);let (mut g,mut c)=Function::new(other)?;let mut q=c.writer(&mut g);let z=q.arg();",
     "q.int_add(z,z)?;w.int_add(y,x)?;","q.int_add(y,z)?;","E0716")
pair("foreign_id","make_guard!(other);let (mut g,mut c)=Function::new(other)?;let z=g.arg();"+a,
     "let _=w.available(ai);","let _=w.available(z);","E0716")
pair("foreign_open","make_guard!(other);let (mut g,mut c)=Function::new(other)?;",
     "let _=c.writer(&mut g);","let _=c.writer(&mut f);","E0716")
pair("stored_proof",a,"let map=std::collections::HashMap::from([(0,y.id())]);"+b+"if let Some(v)=map.get(&0){let _=other.available(*v);}",
     "let map=std::collections::HashMap::from([(0,y)]);"+b+"if let Some(v)=map.get(&0){other.int_add(*v,*v)?;}","E0499")
pair("loop_carry","let mut prev=None;for slot in [&mut a,&mut b]{let mut q=slot.writer(&mut f);",
     "if let Some(id)=prev{let _=q.available(id);}prev=Some(q.arg().id());}",
     "if let Some(v)=prev{q.int_add(v,v)?;}prev=Some(q.arg());}","E0499")
pair("same_typed_helper",a+"fn use_at<'p,'f>(w:&mut Writer<'p,'f>,a:Available<'p,'f,i64>)->Result<(),TryReserveError>{w.int_add(a,a)?;Ok(())}",
     "use_at(&mut w,y)?;",b+"use_at(&mut other,y)?;","E0499")
pair("two_writers",a,"w.int_add(x,x)?;"+b+"let z=other.arg();",b+"w.int_add(x,x)?;let z=other.arg();","E0499")
pair("scoped_return_must_be_proven",a,
     "let z=w.with_result(y,|inner,v|inner.int_add(v,v))?;w.int_add(z,x)?;",
     "let z=w.with_result(y,|_,_|Ok(bi))?;w.int_add(z,x)?;","E0308")
pair("scope_uses_raw_id",a,"let id=y.id();w.with_position(|q|{let _=q.available(id);});",
     "let id=y.id();w.with_position(|q|q.int_add(id,id).map(|_|()))?;","E0308")
def run(name,source):
    path=work/(name+".rs")
    path.write_text(source)
    result=sp.run(rustc+[str(path)],capture_output=True,text=True)
    messages=[json.loads(line) for line in result.stderr.splitlines() if line.startswith('{')]
    errs=[e for e in messages if e["level"]=="error" and e.get("spans")]
    reasons=[(e.get("code") or {}).get("code") or e["message"] for e in errs]
    path.with_suffix(".diagnostic").write_text("".join(e.get("rendered","") for e in errs))
    return result.returncode,sorted(set(reasons))
fails=[]
for name,yes,no,expected in pairs:
    good=run(name+"_ok",yes)
    result,codes=run(name+"_reject",no)
    valid=set(expected.split()) if expected.startswith("E") else {expected}
    if good!=(0,[]) or result!=1 or not codes or set(codes)!=valid:
        fails.append(name)
        print("REVIEW",name,good,result,codes)
    else:
        print("PASS",name,','.join(codes))
if fails:sys.exit("See target/"+v+"/fixtures for "+", ".join(fails))
print("PASS",len(pairs),"positive/negative pairs",flush=True)

counter = work/"weak"
args=rustc[:3]+rustc[7:]+["-Dwarnings","weak.rs","-o",str(counter)]
sp.run(args,check=True)
sp.run([str(counter)],check=True)
