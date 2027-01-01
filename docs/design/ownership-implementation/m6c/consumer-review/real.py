"""Compile original consumers against locked unmodified LLVMKit. Work in a temp dir."""
import os,json, tempfile, subprocess as sp,sys
from pathlib import Path
from oracle import check
here=Path(__file__).resolve().parent
repo=here.parents[4]
def libs():
    text=sp.check_output(["cargo","build","--locked","--release","-p","llvmkit-asmparser","-p","llvmkit-ir","--message-format=json"],text=True,cwd=repo)
    return {entry["target"]["name"]:Path(f) for entry in map(json.loads,text.splitlines()) if entry["reason"]=="compiler-artifact" for f in entry["filenames"] if f.endswith(".rlib")}

def rust(d,src,lib,extra=()):
    binary=Path(d)/"consumer"
    cmd=["rustc","--edition=2024","-C","overflow-checks=yes",src,"-L","dependency="+str(lib["llvmkit_ir"].parent/"deps")]
    for name in ("llvmkit_ir","llvmkit_asmparser"): cmd+=["--extern",name+"="+str(lib[name])]
    if src=="current.rs":
        for size in (16,17):
            code='fn check<S:llvmkit_ir::FunctionSignature>(){} fn main(){ check::<fn('+','.join(["i32"]*size)+')->i32>(); }'
            args=Path(d)/"args.rs"
            args.write_text(code)
            r=sp.run([*cmd[:4],args,*cmd[5:],"--emit=metadata","--out-dir",d],text=True,capture_output=True)
            assert (size==16 and r.returncode==0) or (size==17 and r.returncode and "E0277" in r.stderr and "FunctionSignature" in r.stderr),r.stderr[:400]
            print("actual tuple",size,"accepted" if size==16 else "E0277")
        for tag,replace,expected in [
            ("verified","let _=checked::resolve(&imported,rebuilt);","E0308"),
            ("instruction","add(observed.result());","E0308"),
        ]:
            wrong=Path(d)/"wrong.rs"
            wrong.write_text(Path(src).read_text().replace("imported.verify()?;",replace))
            probe=sp.run([*cmd[:4],wrong,*cmd[5:],"--emit=metadata","--out-dir",d],text=True,capture_output=True)
            assert probe.returncode!=0 and expected in probe.stderr,probe.stderr[:350]
            print(tag,expected)
    sp.run(cmd+["-o",binary,*extra],check=True)
    return sp.check_output([binary,*(["--nocapture"] if extra else [])],text=True)

def main():
    lib=libs()
    with tempfile.TemporaryDirectory() as d:
        ir=rust(d,"current.rs",lib)
        check(ir+"""define i32 @main() {
         %r=call i32 @rebuild(i32 17,i32 4)
         ret i32 %r
        }""",42)
        print("Verified concrete, generic and imported roles plus commuted pair",flush=True)
        if "--record" in sys.argv:Path("evidence/current.ll").write_text(ir)
        assert ir==Path("evidence/current.ll").read_text()
        original=repo/"crates/llvmkit-ir/examples/lifter_session/src/main.rs"
        baseline=rust(d,original,lib).split("-- lifted, verified IR --\n")[1]
        probe=original.read_text()
        for old,new in [
         ("    pc: usize,","    pc: usize,\n    pending: Option<(usize,llvmkit_ir::IntValueId<i32,B>)>,"),
         ("            pc: 0,","            pc: 0,\n            pending:None,"),
         ("b.def_int_var(regs[dst], sum)?;",r'''self.pending=Some((dst,sum));
                b.ins()?.int_add(a,c,"bad\0name")?;
                b.def_int_var(regs[dst], sum)?;''')]:
            assert probe.count(old)==1
            probe=probe.replace(old,new)
        src=Path(d)/"failure.rs"
        src.write_text(probe+"\n"+Path("resumption.rs").read_text())
        recovered=Path(d)/"after.ll"
        os.environ["RECOVERED"]=str(recovered)
        output=rust(d,src,lib,["--test"])
        print(output.strip())
        assert "test result: ok. 1 passed" in output and "ContainsNul" in output and output.count(" = phi i32")==2
        assert baseline==recovered.read_text()
        check(baseline+"""define i32 @main() {
         %r=call i32 @lifted()
         ret i32 %r
        }""",15)
        if "--record" in sys.argv:Path("evidence/lifted.ll").write_text(baseline)
        assert baseline==Path("evidence/lifted.ll").read_text()
        print("Original and resumed session byte-identical. Raw and optimized result 15")
if __name__=="__main__":main()
