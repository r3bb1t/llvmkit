"""Compile downstream controls with the same rlibs used for the real programs."""
import json
from pathlib import Path
import subprocess as sp
import tempfile
from replay_frontend import HERE, execute, tools

RAW = """
use llvmkit_ir::{SsaBuilder,SsaState,Linkage,Module,IrResult};
fn main() -> IrResult<()> {
    let mut m = Module::dynamic("raw")?;
    let mut k = m.layout_token();
    let m = k.module();
    let a = k.globals().add_typed_function::<i32,(i32,),_>("a",Linkage::External)?;
    let b = k.globals().add_typed_function::<i32,(i32,),_>("b",Linkage::External)?;
    let (a,b) = (m.resolve(a)?.as_function(),m.resolve(b)?.as_function());
    let mut sa = SsaState::for_function(m,a)?;
    let mut sb = SsaState::for_function(m,b)?;
    let mut x = SsaBuilder::for_function(&mut k,a,&mut sa)?;
    x.create_block("a")?;
    let mut y = SsaBuilder::for_function(&mut k,b,&mut sb)?;
    y.create_block("b")?;
    Ok(())
}
"""

# Regression for two-phase borrowing when the receiver is reached via DerefMut.
DEREF = """
struct Wrapped(Vec<i32>);
impl std::ops::Deref for Wrapped {
    type Target=Vec<i32>;
    fn deref(&self)->&Self::Target {&self.0}
}
impl std::ops::DerefMut for Wrapped {
    fn deref_mut(&mut self)->&mut Self::Target {&mut self.0}
}
fn main() {
    let mut v = Wrapped(vec![4]);
    v.push(v[0]);
}
"""


def main():
    tools()
    data = sp.check_output(["cargo", "+1.96.0", "build", "--locked", "--example", "incremental",
                            "--message-format=json"], text=True, cwd=HERE)
    libs = {msg["target"]["name"]: Path(f) for msg in map(json.loads, data.splitlines())
            if msg["reason"] == "compiler-artifact" for f in msg["filenames"] if f.endswith(".rlib")}
    app = (HERE / "examples/incremental.rs").read_text()
    with tempfile.TemporaryDirectory() as work:
        source, binary = Path(work) / "app.rs", Path(work) / "app"
        cmd = ["rustc", "+1.96.0", "--edition=2024", "-Ldependency=" + str(libs["bodies"].parent),
               str(source), "--error-format=json", "-o", str(binary)]
        for name in ("bodies", "llvmkit_ir"):
            cmd += ["--extern", f"{name}={libs[name]}"]

        def trial(label, text, *codes):
            source.write_text(text)
            p = sp.run(cmd + (["--emit=metadata"] if codes else []), text=True, capture_output=True)
            if codes:
                msgs = [m for m in map(json.loads, p.stderr.splitlines()) if m.get("level") == "error"]
                hits = [m for m in msgs if (m.get("code") or {}).get("code") in codes
                        or m["message"] in codes]
                assert p.returncode and hits, (label, [(m["message"],m.get("code",{}).get("code")
                    if m.get("code") else None) for m in msgs][:5])
                print(label, (hits[0].get("code") or {}).get("code"), hits[0]["message"], flush=True)
            else:
                assert not p.returncode, p.stderr[:1400]
                if text == app:
                    for n in (0, 4, 30):
                        out = sp.check_output([binary,str(n)])
                        execute(f"split {n}",out,[(x,x+10+5*n) for x in (1,2,9,38)])
                else:
                    sp.run([binary],check=True)
                    print(label, "accepted")

        def insert(anchor, extra):
            assert app.count(anchor) == 1, anchor
            return app.replace(anchor,anchor+"\n"+extra)

        trial("positive",app)
        trial("sequential raw loans",RAW)
        trial("overlapping raw loans",RAW.replace('x.create_block("a")?;', '').replace(
            'y.create_block("b")?;', 'y.create_block("b")?; x.create_block("a")?;'),"E0499")
        trial("direct receiver",DEREF.replace("Wrapped(vec![4])","vec![4]"))
        trial("DerefMut receiver",DEREF,"E0502")
        start = 'let main = unit.declare("main")?;'
        trial("clone unit",insert(start,"let _ = unit.clone();"),"E0599")
        trial("restore state",insert(start,"let _ = &mut unit.extra;"),"E0616")
        trial("share module",insert(start,"fn check<T: Sync>(){} check::<llvmkit_ir::Module<llvmkit_ir::DynBrand>>();"),"E0277")
        root = "bind_unit!(root = &mut unit);"
        trial("same unit twice",insert(root,"bind_unit!(again = &mut unit); let _ = again.target(main)?;"),"E0499")
        trial("target escape",insert(start,"let _ = unit.scope(|g| g.target(main))?;"),"lifetime may not live long enough","E0521")
        split = "let (p, [left, right]) = root.split([front.body, back.body])?;"
        trial("reborrow whole owner during split",insert(split,'let _ = unit.declare("extra")?;'),"E0499")
        trial("grow slot table during split",insert(split,'let _ = root.attach(target)?;'),"E0499")
        trial("clone local",insert(split,"let _ = left.clone();"),"E0599")
        trial("reuse local",insert(split,"left.at(entry,|_| Ok(()))?;"),"E0382")
        trial("second publication",insert(split,"let _ = root.block(a,entry)?;"),"E0499")
        start_y = "let start = y.emit(p)?.argument();"
        trial("two emitters",insert(start_y,"let old = x.emit(p)?; let _ = y.emit(p)?; let _ = old.argument();"),"E0499")
        trial("terminate via reborrow",insert(start_y,"x.emit(p)?.ret(input)?;"),"E0599")
        trial("sibling input",insert(start_y,"let _ = y.emit(p)?.add(input,1)?;"),"E0521","lifetime may not live long enough")
        trial("sibling result",app.replace("y.ret(p, amount)","y.ret(p, value)"),"E0521","lifetime may not live long enough")
        trial("ret consumes",insert("x.ret(p, extended)?;","let _ = x.emit(p)?;"),"E0382")
        trial("foreign target",app.replace("let target = root.target(tail)?;",
            "bind_unit!(foreign = &mut peer); let target = foreign.target(other)?;"),"E0597","E0716","E0521")
        trial("foreign publisher",insert(start_y,"""
            bind_unit!(foreign = &mut peer);
            let (q,[_z]) = foreign.split([alien])?;
            let _ = x.emit(q)?;"""),"E0597","E0716","E0521")
        trial("escape ordinary visit",insert("let mut block = g.block(a, entry)?;", """
            let arg = block.argument();
            let mut other = g.block(b,exit)?;
            let _ = other.add(arg,1)?;"""),"E0499")


if __name__ == "__main__":
    main()
