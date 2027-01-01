"""Internal shape and replacement experiments. See ../UPSTREAM.md."""
from pathlib import Path
import subprocess as sp
import sys
import tempfile

sys.path.insert(0,str(Path(__file__).resolve().parents[2]/"emission/refine"))
from oracle import check_tools, verify, OPT

source = Path("relationships.rs").read_text()
cases = [
    ("different facts on data", "narrow.select(recovered, mask)", "narrow.select(wide, mask)"),
    ("independent lane count", "narrow.select(recovered, mask)",
     """def(1).lanes(|separate| separate.bind(def(1),|x| {
         let alien=x.comparison(x).admit(def(3)).unwrap();
         narrow.select(recovered,alien)
     }).unwrap())"""),
    ("replace with source", "request.reuse(narrow)", "request.reuse(wide)"),
    ("candidate belongs to other visit", "request.admit(def(5))",
     "at(&ROWS, |other|request.admit(other.get(0).unwrap()))"),
    ("answer to another request", "Ok(request.reuse(narrow))",
     "{ let _ = target.choose(|_other| Ok(request.reuse(narrow))); Err(Rejected) }"),
]
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp)/"trial.rs"
    out = Path(tmp)/"trial"
    cmd = ["rustc","+1.96.0","--edition=2024",str(path),"-o",str(out)]
    path.write_text(source)
    sp.run([*cmd,"-Dwarnings"],check=True)
    sp.run([out],check=True)
    for name,old,new in cases:
        assert source.count(old)==1,old
        path.write_text(source.replace(old,new))
        p = sp.run([*cmd,"--emit=metadata"],capture_output=True,text=True)
        print(name,p.stderr.splitlines()[0] if p.stderr else "compiled")
        assert p.returncode and ("E0521" in p.stderr or "lifetime may not live long enough" in p.stderr),p.stderr
    # An incorrect private introduction rule still compiles, but fails the runtime control.
    path.write_text(source.replace("row.count == self.0.0 && row.bits == self.1","row.bits == self.1"))
    sp.run(cmd,check=True)
    p = sp.run([out],capture_output=True)
    assert p.returncode and b"is_err" in p.stderr,p.stderr
    print("admitting a scalable candidate as fixed compiled, independent assertion caught it")

check_tools()
for count in ["4","vscale x 4"]:
    narrow,wide,mask = (f"<{count} x i{b}>" for b in [11,37,1])
    ir = f"""define {narrow} @inverse({narrow} %x, {narrow} %y, {wide} %z) {{
    %extended = zext {narrow} %x to {wide}
    %test = icmp eq {wide} %extended, %z
    %original = trunc {wide} %extended to {narrow}
    %r = select {mask} %test, {narrow} %original, {narrow} %y
    ret {narrow} %r
}}"""
    verify(count,ir)
    simplified = sp.check_output([OPT,"-passes=instsimplify,verify","-S","-o","-","-"],text=True,input=ir)
    assert "trunc " not in simplified and f"{narrow} %x, {narrow} %y" in simplified.split("select ")[1],simplified
    wrong = ir.replace("%original,","%y,")
    verify(count+" wrong same-typed substitution",wrong)
    if count=="4":
        caller = f"""define i32 @witness() {{
    %v = call {narrow} @inverse({narrow} splat (i11 1), {narrow} splat (i11 2), {wide} splat (i37 1))
    %x = extractelement {narrow} %v, i32 0
    %out = zext i11 %x to i32
    ret i32 %out
}}"""
        for body,answer in [(ir,1),(wrong,2)]:
            probe = body.replace(") {",") alwaysinline {")+"\n"+caller
            actual = sp.check_output([OPT,"-passes=always-inline,instcombine,verify","-S","-o","-","-"],
                                     text=True,input=probe)
            assert f"ret i32 {answer}" in actual.split("@witness()")[1],actual
            print("concrete fixed vector caller returned",answer)
