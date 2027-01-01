"""Only the private copy gets the additional ir_builder child module."""
from collections import Counter
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
from measure import setup
from replay_frontend import HERE, tools, execute, build


def run(tmp):
    lab = setup(tmp)
    src = tmp / "crates/llvmkit-ir/src"
    with (src / "ir_builder.rs").open("a") as out:
        out.write("\npub mod window;\n")
    shutil.copy(HERE/"window.rs", src/"ir_builder/window.rs")
    shutil.copy(HERE/"window_client.rs",lab/"examples/window.rs")
    env = dict(os.environ,CARGO_TARGET_DIR=str(tmp/"target"),CARGO_INCREMENTAL="0")
    data = sp.check_output(["cargo","+1.96.0","build","--locked","--example","window",
                            "--message-format=json-render-diagnostics"],text=True,cwd=lab,env=env)
    lib = next(Path(f) for m in map(json.loads,data.splitlines()) if m.get("reason")=="compiler-artifact"
               and m["target"]["name"]=="llvmkit_ir" for f in m["filenames"] if f.endswith(".rlib"))
    p = sp.run([tmp/"target/debug/examples/window"],check=True,capture_output=True)
    lines = p.stderr.decode().splitlines()
    counts = Counter(lines[lines.index("BEGIN")+1:lines.index("END")])
    print("two parked positions",dict(counts),flush=True)
    assert counts["position"] == 2 and counts["publish"] == 67 and counts["typed-call"] == 1
    original = sp.check_output([build("rounds"),"alternate"],stderr=sp.PIPE)
    assert p.stdout == original
    execute("identical to alternating",p.stdout,[(n,n+96) for n in (1,2,11,38)])
    text = (HERE/"window_client.rs").read_text()
    for needle, mutation, errors in [
        ("v = y.add(p, v, 2)?;", "v = y.add(p, u, 2)?;",["E0521","lifetime may not live long enough"]),
        ("x.ret(p, answer)?;", "x.ret(p, answer)?; let _ = x.argument();",["E0382"]),
        ("let mut u = x.argument();", "let _ = key.module(); let mut u = x.argument();",["E0502"]),
        ("y.ret(p, v)", "y.ret(p, v)?; Ok(v)",["lifetime may not live long enough","E0521"]),
        ("let mut u = x.argument();", "let _ = x.label; let mut u = x.argument();",["E0616"]),
    ]:
        assert text.count(needle) == 1
        path = tmp/"trial.rs"
        path.write_text(text.replace(needle,mutation))
        result = sp.run(["rustc","+1.96.0","--edition=2024","--emit=metadata","--error-format=json",
                         "-Ldependency="+str(lib.parent),"--extern","llvmkit_ir="+str(lib),
                         path,"-o",tmp/"trial.rmeta"],text=True,capture_output=True,env=env)
        rows = [m for m in map(json.loads,result.stderr.splitlines()) if m.get("level")=="error"]
        hits = [m for m in rows if (m.get("code") or {}).get("code") in errors or m["message"] in errors]
        assert result.returncode and hits,(mutation,result.stderr[:1600])
        print(mutation,(hits[0].get("code") or {}).get("code"),hits[0]["message"])


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        run(Path(work))
