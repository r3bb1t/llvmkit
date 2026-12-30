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
sp.run(cargo+["run","--locked","--quiet"],check=True)
work=target/"fixtures"
work.mkdir(exist_ok=True)
rustc=["rustc","+"+v,"--edition=2024","--crate-type=lib","--emit=metadata",
       "--out-dir",str(work),"-L","dependency="+str(artifacts["generativity"].parent),
       "--extern","operand_probe="+str(artifacts["operand_probe"]),"--error-format=json"]
head="""#![forbid(unsafe_code)]
use operand_probe::*;
pub fn test() -> Result<()> {
    make_guard!(key);
    let (mut f,mut entry)=Draft::new(key)?;
    let mut left=f.block()?;
    let mut right=f.block()?;
    let arg=f.arg();
    let four=f.constant(4_i64)?;
    let zero=f.constant(0_i64)?;
    let narrow=f.constant(2_i32)?;
    let base=entry.writer(&mut f).int_add(arg, four)?;
    let mut writer=left.writer(&mut f);
"""
def unit(text):return head+text+"\n    Ok(())\n}\n"
pairs=[]
def pair(name,prefix,good,bad,code):
    pairs.append((name,unit(prefix+"\n    "+good),unit(prefix+"\n    "+bad),code))
local="    let local=writer.int_add(base,four)?;"
pair("saved_id",local+"\n    let id=local.id();",
     "let x=writer.available(id)?;\n    writer.int_add(x, four)?;",
     "writer.int_add(id, four)?;","E0277")
pair("id_on_right",local,"writer.int_add(base,local)?;","writer.int_add(base,local.id())?;","E0277")
pair("id_erases_fact","    let saved=base.id();","writer.int_add(base,four)?;","writer.int_add(saved,four)?;","E0277")
pair("width","","writer.int_add(four,base)?;","writer.int_add(four,narrow)?;","E0271")
pair("width_reverse","","writer.int_add(narrow,narrow)?;","writer.int_add(narrow,arg)?;","E0271")
pair("cross_block",local,"right.writer(&mut f).int_add(base,four)?;",
     "right.writer(&mut f).int_add(local,four)?;","E0499")
pair("drop_writer",local+"\n    drop(writer);","right.writer(&mut f).int_add(base,four)?;",
     "right.writer(&mut f).int_add(local,four)?;","E0499")
pair("assert_global",local,"let _:Int<'_,i64,AllBlocks> = base;",
     "let _:Int<'_,i64,AllBlocks> = local;","E0308")
pair("constant_and_argument",local,"let _:Int<'_,i64,Constant> = writer.int_add(four,four)?;",
     "let _:Int<'_,i64,Constant> = writer.int_add(arg,four)?;","E0308")
pair("both_global","","let _:Int<'_,i64,AllBlocks> = base;",
     "let _:Int<'_,i64,AllBlocks> = writer.int_add(arg,base)?;","E0308")
pair("constant_reuse","    let r=writer.int_add(base,zero)?;",
     "if let Some(v)=writer.for_all_blocks(r.id())?{right.writer(&mut f).int_add(v,four)?;}",
     "right.writer(&mut f).int_add(r,four)?;","E0499")
pair("sibling_cast",local,"let id=local.id();let _=right.writer(&mut f).available(id);",
     "let id=local.id();let _=right.writer(&mut f).int_add(id,four);","E0277")
pair("scope_escape","","let _x=writer.with_position(|w|w.int_add(four,four))?;",
     "let _x=writer.with_position(|w|w.int_add(arg,four))?;","lifetime may not live long enough")
pair("entry_with_scope","","let _x=entry.writer(&mut f).with_position(|w|w.int_add(arg,four))?;",
     "let _x=left.writer(&mut f).with_position(|w|w.int_add(arg,four))?;","lifetime may not live long enough")
pair("map",local,"let _v=std::collections::HashMap::from([(0,arg),(1,base)]);",
     "let _v=std::collections::HashMap::from([(0,base),(1,local)]);","E0308")
pair("foreign_argument","    make_guard!(other);let (g,_)=Draft::new(other)?;","writer.int_add(arg,base)?;",
     "writer.int_add(g.arg(),base)?;","E0716")
pair("foreign_constant","    make_guard!(other);let (mut g,_)=Draft::new(other)?;let c=g.constant(4_i64)?;",
     "writer.int_add(four,base)?;","writer.int_add(c,base)?;","E0716")
pair("foreign_entry","    make_guard!(other);let (mut g,mut e)=Draft::new(other)?;let a=g.arg();let z=e.writer(&mut g).int_add(a,a)?;",
     "writer.int_add(base,base)?;","writer.int_add(z,base)?;","E0716")
pair("retag_writer","","let _:Writer<'_, '_,AllBlocks>=entry.writer(&mut f);",
     "let _:Writer<'_, '_,AllBlocks>=left.writer(&mut f);","E0308")
pair("forge",local,"let _x=base;",
     "let _x:Int<'_,i64,AllBlocks>=Int{id:local.id(),scope:std::marker::PhantomData};","E0451")
pair("no_fold","    let mut plain=writer.without_folding();",
     "let x=plain.int_add(four,four)?;plain.int_add(x,base)?;",
     "let _:Int<'_,i64,Constant>=plain.int_add(four,four)?;","E0308")
pair("no_fold_scope","    let mut plain=writer.without_folding();",
     "let _=plain.with_position(|q|q.int_add(four,four).map(|x|x.id()))?;",
     "let _=plain.with_position(|q|q.int_add(four,four))?;","lifetime may not live long enough")
pair("no_fold_cross","    let mut plain=writer.without_folding();let x=plain.int_add(four,four)?;",
     "let id=x.id();let _=right.writer(&mut f).available(id);",
     "right.writer(&mut f).int_add(x,base)?;","E0499")
pair("nonvalue","","writer.int_add(arg,four)?;","writer.int_add(true,four)?;","E0277")
pair("nonvalue_rhs","","writer.int_add(arg,four)?;","writer.int_add(arg,true)?;","E0277")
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


for name,_,_,code in pairs:
    diag=(work/(name+"_reject.diagnostic")).read_text()
    assert ("writer.available(id)?" in diag)==(code=="E0277" and not name.startswith("nonvalue")),(name,diag)
    assert "accept!" not in diag,name


    if code=="E0277":
        assert diag.count("error[E0277]")==1,(name,diag)
        if name.startswith("nonvalue"):assert "expected an IR integer operand" in diag
        else: assert "this writer needs proof that it can use this integer" in diag
    if code=="E0271": assert "expected " in diag and "found " in diag
print("PASS single, distinct errors for wrong kind and missing evidence.")
result, codes=run("generic_chain",Path("chain.rs").read_text())
assert result==0 and not codes,codes
print("PASS generic helper with 3 chained additions across scopes, widths and folding policies.")

message=(work/"saved_id_reject.diagnostic").read_text()
assert "IdentityOnly" in message and "local.id()" in message and "availability is unknown here" in message
print("PASS rustc traces the lost evidence to the id() call.")
