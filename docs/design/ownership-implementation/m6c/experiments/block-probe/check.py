"""Run the isolated switch probe and compile each misuse beside a valid control."""
from pathlib import Path
import json
import os
import subprocess as sp
import sys

os.chdir(Path(__file__).resolve().parent)
version = sys.argv[1] if len(sys.argv)>1 else "1.96.0"
if not version.replace(".", "").isalnum():
    raise SystemExit("Use a Rust version or stable")
compiler = "+" + version
target = Path("target",version).resolve()
os.environ["CARGO_TARGET_DIR"] = str(target)
print(sp.check_output(["rustc",compiler,"--version"],text=True).strip(),flush=True)
cargo = ["cargo",compiler]
records = sp.check_output(cargo+["build","--locked","--lib","--quiet","--message-format=json"],text=True)
artifacts = {e["target"]["name"]:Path(f) for e in map(json.loads,records.splitlines())
             if e["reason"]=="compiler-artifact" for f in e["filenames"] if f.endswith(".rlib")}
sp.run(cargo+["run","--locked","--quiet"],check=True)
work = target/"fixtures"
work.mkdir(exist_ok=True)
rustc = ["rustc",compiler,"--edition=2024","--crate-type=lib","--emit=metadata",
         "--out-dir",str(work),"-L","dependency="+str(artifacts["generativity"].parent),
         "--extern","block_probe="+str(artifacts["block_probe"]),"--error-format=json"]

imports = """#![forbid(unsafe_code)]
use block_probe::*;
use std::collections::HashMap;
"""
setup = """    make_guard!(key);
    let (mut f,entry) = Function::new(key)?;
    let (selector,wide) = f.parameters();
    let (exit,exit_body) = f.append_block::<()>()?.split();
    let (join,body) = f.append_block::<(i64,)>()?.split();
"""
start = """    let mut sw = entry.switch(&mut f,selector,exit.incoming(()))?;
"""
foreign = """    make_guard!(key2);
    let (mut g,entry2)=Function::new(key2)?;
    let (selector2,wide2)=g.parameters();
    let (join2,body2)=g.append_block::<(i64,)>()?.split();
"""
case = "sw.add_case(&mut f,7_i32,join.incoming((wide,)))?;"
done = "sw.finish(&mut f)?;"
seal = "join.seal(&mut f).map_err(|e|e.reason)?;"
pairs = []
def pair(name, good, bad, error, before="", pre=setup+start):
    def unit(body):
        return imports+"pub fn trial()->Result<()> {\n"+pre+before+"\n    "+body+"\n    Ok(())\n}\n"
    pairs.append((name,unit(good),unit(bad),error))
def changed(name,old,new,error,source=case,before=""):
    assert old in source
    pair(name,source,source.replace(old,new),error,before)

changed("wrong_key_width","7_i32","7_i64","E0277")
changed("argument_as_key","7_i32","selector","E0277")
changed("float_key","7_i32","7.0_f32","E0277")
changed("wrong_constant_width","ConstantInt::new(7_i32)","ConstantInt::new(7_i64)","E0277",
        case.replace("7_i32","ConstantInt::new(7_i32)"))
changed("wrong_phi_type","(wide,)","(selector,)","E0277")
changed("missing_argument","(wide,)","()","E0277")
changed("extra_argument","(wide,)","(wide,wide)","E0277")
changed("wrong_order","(selector,wide)","(wide,selector)","E0277",
        case.replace("(wide,)","(selector,wide)"),"    let (join,_)=f.append_block::<(i32,i64)>()?.split();")
changed("nonempty_to_plain","exit.incoming(())","exit.incoming((wide,))","E0277",
        case.replace("join.incoming((wide,))","exit.incoming(())"))
changed("label_as_target","join.incoming((wide,))","join.id()","E0277")
pair("bare_block_with_phi","sw.add_case(&mut f,7_i32,&exit)?;",
     "sw.add_case(&mut f,7_i32,&join)?;","E0277")
pair("bare_default_with_phi","let _=entry.switch(&mut f,selector,&exit)?;",
     "let _=entry.switch(&mut f,selector,&join)?;","E0277",pre=setup)
pair("bare_branch_with_phi","body.br(&mut f,&exit)?;","body.br(&mut f,&join)?;","E0277")
pair("bare_after_phi","sw.add_case(&mut f,0_i32,exit.incoming((wide,)))?;",
     "sw.add_case(&mut f,0_i32,&exit)?;","E0277","    let exit=exit.add_phi::<i64>(&mut f)?;")
pair("bare_after_seal","sw.add_case(&mut f,7_i32,&exit)?;exit.seal(&mut f).map_err(|e|e.reason)?;",
     "exit.seal(&mut f).map_err(|e|e.reason)?;sw.add_case(&mut f,7_i32,&exit)?;","E0382")
pair("scoped_bare","sw.with_cases(&mut f,|c|c.add_case(7_i32,&exit))?;",
     "sw.with_cases(&mut f,|c|c.add_case(7_i32,&join))?;","E0277")
pair("id_as_authority","let _=join.incoming((wide,));","let _=join.id().incoming((wide,));","E0599")
pair("clone_target","let _=join.id().clone();","let _=join.clone();","E0599")
pair("clone_switch","let _=sw.id().clone();","let _=sw.clone();","E0599")
pair("clone_body","let _=body.id().clone();","let _=body.clone();","E0599")
pair("double_ret","body.ret(&mut f,4)?;","body.ret(&mut f,4)?; body.ret(&mut f,5)?;","E0382")
pair("reuse_switch_source","body.ret(&mut f,4)?;","entry.ret(&mut f,4)?;","E0382")
pair("return_width","body.ret(&mut f,1_i64)?;","body.ret(&mut f,1_i32)?;","E0308")
pair("second_switch","let _=body.switch(&mut f,selector,exit.incoming(()))?;",
     "let _=entry.switch(&mut f,selector,exit.incoming(()))?;","E0382")
pair("after_finish",case+done,done+case,"E0382")
pair("id_after_finish","let id=sw.finish(&mut f)?; f.case_count(id)?;",
     "let mut id=sw.finish(&mut f)?; id.add_case(&mut f,7_i32,join.incoming((wide,)))?;","E0599")
pair("after_seal",case+seal,seal+case,"E0382")
pair("double_seal",seal,seal+seal,"E0382")
pair("stale_target","sw.add_case(&mut f,7_i32,to)?;"+seal,
     seal+"sw.add_case(&mut f,7_i32,to)?;","E0505","    let to=join.incoming((wide,));")
pair("stale_in_map","sw.add_case(&mut f,7_i32,buffer.remove(&3).unwrap())?;"+seal,
     seal+"sw.add_case(&mut f,7_i32,buffer.remove(&3).unwrap())?;","E0505",
     "    let mut buffer=HashMap::from([(3,join.incoming((wide,)))]);")
pair("old_shape","sw.add_case(&mut f,7_i32,to)?;let _=exit.add_phi::<i64>(&mut f)?;",
     "let _=exit.add_phi::<i64>(&mut f)?;sw.add_case(&mut f,7_i32,to)?;","E0505",
     "    let to=exit.incoming(());")
pair("late_phi_type","exit.add_incoming(&mut f,source,(wide,))?;",
     "exit.add_incoming(&mut f,source,(selector,))?;","E0277",
     "    let exit=exit.add_phi::<i64>(&mut f)?;",setup+"    let source=entry.id();\n"+start)
pair("new_shape","sw.add_case(&mut f,8_i32,exit.incoming((wide,)))?;",
     "sw.add_case(&mut f,8_i32,exit.incoming(()))?;","E0277","    let exit=exit.add_phi::<i64>(&mut f)?;")
pair("untyped_phi","let _=exit.add_phi::<i64>(&mut f)?;","let _=exit.add_phi::<f64>(&mut f)?;","E0277")
pair("non_integer_signature","let _=f.append_block::<(i32,)>()?.split();",
     "let _=f.append_block::<(String,)>()?.split();","E0277")
pair("br_after_seal","body.br(&mut f,join.incoming((wide,)))?;"+seal,
     seal+"body.br(&mut f,join.incoming((wide,)))?;","E0382")
pair("saved_switch_map","let _ = map.remove(&3).unwrap().finish(&mut f)?;",
     done,"E0382","    let mut map=HashMap::from([(3,sw)]);")
pair("guard_reuse","let _=f.parameters();","let _=Function::new(key)?;","E0382")
changed("foreign_argument","(wide,)","(wide2,)","E0716",before=foreign)
changed("foreign_destination","join.incoming((wide,))","join2.incoming((wide2,))","E0716",before=foreign)
changed("foreign_loan","&mut f","&mut g","E0716",before=foreign)
pair("foreign_return","body.ret(&mut f,1)?;","body.ret(&mut g,1)?;","E0716",foreign)
pair("foreign_id","let _=f.case_count(sw.id())?;","let _=g.case_count(sw.id())?;","E0716",foreign)
pair("foreign_selector","let _=entry.switch(&mut f,selector,exit.incoming(()))?;",
     "let _=entry.switch(&mut f,selector2,exit.incoming(()))?;","E0716",foreign,setup)
pair("foreign_predecessor","let _=join.add_incoming(&mut f,body.id(),(wide,));",
     "let _=join.add_incoming(&mut f,body2.id(),(wide,));","E0716",foreign)
pair("cross_function_map","let _=HashMap::from([(0,join),(1,same)]);",
     "let _=HashMap::from([(0,join),(1,join2)]);","E0716",
     foreign+"    let (same,_)=f.append_block::<(i64,)>()?.split();")
pair("two_loans","let _=cases.id();let _=f.parameters();",
     "let _=f.parameters();let _=cases.id();","E0502","    let cases=sw.cases(&mut f);")
pair("finish_while_borrowed","let _=cases.id();"+done,done+"let _=cases.id();","E0505",
     "    let cases=sw.cases(&mut f);")
pair("scope_escape","let _=sw.with_cases(&mut f, |c| c.id());",
     "let _=sw.with_cases(&mut f, |c| c);","lifetime may not live long enough")
pair("scoped_width","sw.with_cases(&mut f,|c|c.add_case(7_i32,join.incoming((wide,))))?;",
     "sw.with_cases(&mut f,|c|c.add_case(7_i64,join.incoming((wide,))))?;","E0277")
pair("scoped_nonconstant","sw.with_cases(&mut f,|c|c.add_case(7_i32,join.incoming((wide,))))?;",
     "sw.with_cases(&mut f,|c|c.add_case(selector,join.incoming((wide,))))?;","E0277")
pair("scope_after_finish","sw.with_cases(&mut f,|c|c.id());"+done,
     done+"sw.with_cases(&mut f,|c|c.id());","E0382")
pair("owner_escape","Function::with(|_,_|Ok(()))?;",
     "let _=Function::with(|f,_|Ok(f.parameters().0))?;","lifetime may not live long enough",pre="")
pair("swap_live_target","sw.add_case(&mut f,0_i32,to)?;std::mem::swap(&mut join,&mut alt);",
     "std::mem::swap(&mut join,&mut alt);sw.add_case(&mut f,0_i32,to)?;","E0502",
     "    let mut join=join;let (mut alt,_)=f.append_block::<(i64,)>()?.split();let to=join.incoming((wide,));")
pair("scoped_seal","sw.with_cases(&mut f,|c|c.add_case(3_i32,to))?;"+seal,
     seal+"sw.with_cases(&mut f,|c|c.add_case(3_i32,to))?;","E0505",
     "    let to=join.incoming((wide,));")
pair("wrong_signature_in_map","let _=HashMap::from([(0,join),(1,same)]);",
     "let _=HashMap::from([(0,join),(1,exit)]);","E0308","    let (same,_)=f.append_block::<(i64,)>()?.split();")
pair("reopen_through_observation","let saved=sw.id();"+done+"let _=f.case_count(saved)?;",
     "let saved=sw.id();"+done+"let _=saved.cases(&mut f);","E0599")
pairs.append(("untrusted_constant",imports+"pub struct Fake;",
    imports+"pub struct Fake; impl CaseValue<i32> for Fake { fn value(self)->i32 {1} }","E0277"))

def compile_one(name, source):
    src=work/(name+".rs")
    src.write_text(source)
    result=sp.run(rustc+[str(src.relative_to(Path.cwd()))],capture_output=True,text=True)
    diagnostics = [json.loads(line) for line in result.stderr.splitlines() if line.startswith("{")]
    errors = [d for d in diagnostics if d["level"]=="error" and not d["message"].startswith("aborting")]
    report="\n".join(d["rendered"].strip() for d in errors)
    codes={d["code"]["code"] if d.get("code") else d["message"] for d in errors}
    if result.returncode:
        (work/(name+".txt")).write_text((report or result.stderr).strip()+"\n")
    return result.returncode,codes,report

old_count=len(pairs)
from single_cases import register
register(pair)
fail=[]
key_diagnostic = "this switch case requires an integer constant of type i32"
phi_diagnostic = "this block expects incoming PHI values matching `(i64,)`"
for name,yes,no,expected in pairs:
    ok,_,_ = compile_one(name+"_ok",yes)
    bad,codes,report = compile_one(name+"_reject",no)
    if name in {"bare_block_with_phi","bare_default_with_phi","bare_after_phi","label_as_target"}:
        if "block.incoming(values)" not in report or key_diagnostic in report:
            fail.append(name+" diagnostic")
    if name in {"wrong_phi_type","missing_argument","extra_argument"}:
        if phi_diagnostic not in report or "operand::" in report or key_diagnostic in report:
            fail.append(name+" diagnostic")
    if name in {"argument_as_key","wrong_key_width","scoped_nonconstant"}:
        if key_diagnostic not in report or phi_diagnostic in report:
            fail.append(name+" diagnostic")
    if ok or bad!=1 or expected not in codes:
        fail.append(name)
        print("FAIL",name,ok,bad,codes,"expected",expected)
    else:
        print("PASS",name,expected)
if fail:
    sys.exit("Inspect "+str(work)+" for "+", ".join(fail))
print("PASS",old_count,"adapted split controls and",len(pairs)-old_count,"additional single-block controls")
print("PASS case and PHI diagnostics identify the expected type without confusing the two",flush=True)
weak=work/"weak"
sp.run(["rustc",compiler,"--edition=2024","-Dwarnings","weak.rs",
        "-L","dependency="+str(artifacts["generativity"].parent),
        "--extern","block_probe="+str(artifacts["block_probe"]),"-o",str(weak)],check=True)
sp.run([str(weak)],check=True)
