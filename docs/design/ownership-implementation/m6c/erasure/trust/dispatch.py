"""Two local protections for handwritten methods. Modify only temporary lab copies."""
from pathlib import Path
import os
import subprocess as sp
import sys
import tempfile

root = Path(__file__).resolve().parent
sys.path.insert(0,str(root.parent/"catalog"))
import variants


def change(path, old, new):
    before = path.read_text()
    assert before.count(old)==1,old
    path.write_text(before.replace(old,new))


def prepare(path,bind):
    variants.prepare(path,"hybrid")
    src = path/"src"
    builder = src/"ir_builder.rs"
    if bind:
        anchor = "impl<'g> Builder<'g> {"
        change(builder,anchor,(root/"bind.rs").read_text()+"\n"+anchor)
        change(builder,"// Regular methods begin.","bind! {")
        change(builder,"// Regular methods end.","}")
    # Recording NoFolder in both copies. Observe the actual operation and
    # arguments passed to folding, independently of the stored row.
    change(builder,"hook: Option<Hook>,","hook: Option<Hook>,\n    recorded: Option<(Opcode,[usize;2])>,")
    change(builder,"hook: None,","hook: None,\n        recorded: None,")
    change(builder,"self.hook = Some(rule.direct);",
           "self.recorded = Some((O::CODE,[x.0,y.0]));\n        self.hook = Some(rule.direct);")
    builder.write_text(builder.read_text()+"\n"+(root/"guard.rs").read_text())
    lib = src/"lib.rs"
    lib.write_text(lib.read_text()+"\npub use ir_builder::guard;\n")
    # Independent client contract. Knows the original names even if the
    # shared operation inventory is itself changed.
    (path/"examples/dispatch.rs").write_text("""
use catalog::{scope,Opcode};
fn main() {
    catalog::guard();
    println!("guard passed");
    scope(|b| {
        let x=b.parameter::<i32>();
        let y=b.parameter::<i32>();
        let a=b.int_add(x,y);
        let s=b.int_sub(x,y);
        assert_eq!(b.observe(a).unwrap().opcode, Opcode::Add,"independent addition");
        assert_eq!(b.observe(s).unwrap().opcode, Opcode::Sub,"independent subtraction");
    });
    println!("independent caller passed");
}
""")
    return builder


def run_cases(path, bind):
    builder = prepare(path,bind)
    inventory = path/"src/instruction.rs"
    entry = "self.emit::<Add, T>(x, y, Default::default())"
    for case in ["clean","misroute","reverse","folder","stored","coupled"]:
        sources = {p:p.read_text() for p in (builder,inventory)}
        if case in ("misroute","coupled"):
            change(builder,entry,entry.replace("Add","Sub"))
        if case=="coupled":
            change(builder,"self.emit::<Sub, T>(x, y, Default::default())\n    }\n    /// Emit FSub",
                   entry+"\n    }\n    /// Emit FSub")
            change(inventory,"Add Wrapping int_add;","Add Wrapping int_sub;")
            change(inventory,"Sub Wrapping int_sub;","Sub Wrapping int_add;")
        if case=="reverse":
            change(builder,entry,entry.replace("x, y","y, x"))
        if case=="folder":
            change(builder,"recorded = Some((O::CODE,","recorded = Some((Opcode::Sub,")
        if case=="stored":
            change(builder,"op: O::CODE,","op: Opcode::Sub,")
        p = sp.run(["cargo","+1.96.0","run","--locked","--example","dispatch"],cwd=path,
                   env={**os.environ,"CARGO_TARGET_DIR":str(path/"target")},capture_output=True,text=True)
        for file,original in sources.items():
            file.write_text(original)
        if case=="clean":
            assert p.returncode==0 and "independent caller passed" in p.stdout,p.stderr
            print(path.name,case,"ok")
        elif case=="misroute" and bind:
            assert p.returncode and "E0308" in p.stderr and "expected" in p.stderr,p.stderr
            print(path.name,case,"compile rejection",p.stderr.split("error[E0308]")[1][:290])
        elif case=="coupled":
            assert p.returncode and "guard passed" in p.stdout and "independent addition" in p.stderr,p.stderr
            print(path.name,case,"shared guard passed, independent caller caught it")
        else:
            assert p.returncode and "guard passed" not in p.stdout and "int_add" in p.stderr and "panicked" in p.stderr,p.stderr
            print(path.name,case,"route test caught it")


def internal(path):
    sys.path.insert(0,str(root.parents[1]/"emission"))
    import editor
    def queries():
        file = path/"src/ir_builder.rs"
        src = file.read_text()
        doc = dict(uri=file.as_uri())
        editor.send(method="textDocument/didOpen",params={"textDocument":dict(
            **doc,text=src,languageId="rust",version=1)})
        call = "self.emit::<Add, T>(x, y, Default::default())"
        for token in ("emit","Add"):
            before = src[:src.index(call)+call.index(token)+1]
            args = dict(textDocument=doc,position=dict(line=before.count("\n"),
                        character=len(before.split("\n")[-1])))
            defs = editor.call("textDocument/definition",args)
            print("body definition",token,end=" ")
            for item in defs or []:
                target = Path(item["uri"].removeprefix("file://"))
                n = item["range"]["start"]["line"]
                print(target.name,n+1,target.read_text().splitlines()[n].strip()[:90],end=" | ")
            print()
        errors = [d for d in editor.call("textDocument/diagnostic",dict(textDocument=doc))["items"]
                  if d.get("severity")==1]
        print("body errors",len(errors))
        assert not errors,errors[:1]
    editor.run(path,queries)


if sys.argv[1:2]==["probe"]:
    internal(Path(sys.argv[2]))
    sys.exit()

for bound in (False,True):
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)/("bound" if bound else "plain")
        if sys.argv[1:] in (["editor"],["internal"],["literal"]):
            prepare(path,bound)
            if bound and sys.argv[1]=="literal":
                builder = path/"src/ir_builder.rs"
                change(builder, "$b:ident.$call:ident::", "$b:ident.emit::")
                change(builder, "emitter_only!($call);", "")
                change(builder, "$b.$call::", "$b.emit::")
            variants.compile_at(path,["run","--locked","--example","client"])
            script = variants.__file__ if sys.argv[1]=="editor" else __file__
            p = sp.run([sys.executable,script,"probe",path],check=True,
                       env={**os.environ,"CARGO_TARGET_DIR":str(path/"target")},capture_output=True,text=True)
            print(path.name,p.stdout,flush=True)
            if sys.argv[1]=="editor":
                assert "external references 2" in p.stdout and "diagnostic errors 0" in p.stdout
                assert "definition src/ir_builder.rs" in p.stdout and "pub fn int_add<T: Integer>" in p.stdout
            else:
                assert "body definition Add instruction.rs" in p.stdout
                found = "body definition emit ir_builder.rs" in p.stdout
                assert found or (bound and sys.argv[1]=="literal"),p.stdout
        else:
            run_cases(path,bound)
