"""Production-only controls. Use the existing external Cargo manifest unchanged."""
import json
from pathlib import Path
import subprocess as sp
import tempfile
from lab import HERE,execute,tools


def run(tmp):
    data=sp.check_output(["cargo","+1.96.0","build","--lib","--locked","--message-format=json"],
                         cwd=HERE.parent/"functions",text=True)
    artifact=next(m for m in map(json.loads,data.splitlines()) if
                  m["reason"]=="compiler-artifact" and m["target"]["name"]=="llvmkit_ir")
    lib=next(Path(f) for f in artifact["filenames"] if f.endswith(".rlib"))
    print("production",lib,flush=True)
    for name in ("claims","exclusive","heterogeneous"):
        source=HERE/(name+".rs")
        exe=tmp/name
        cmd=["rustc","+1.96.0","--edition=2024","--extern",f"llvmkit_ir={lib}",
             "-Ldependency="+str(lib.parent),"-o",exe]
        sp.run([*cmd,source],check=True)
        p=sp.run([exe],capture_output=True,check=True)
        if name=="claims":
            assert b"MissingTerminator" in p.stderr and b"unfinished" in p.stderr
            print(p.stderr.decode(),flush=True)
        execute(name,p.stdout,[(1,1),(3,3),(7,7)] if name=="heterogeneous" else [(1,42),(3,42)])
        if name=="heterogeneous":
            swapped=tmp/"swapped.rs"
            text=source.read_text()
            assert text.count("head.call((n, 7i64))")==1
            swapped.write_text(text.replace("head.call((n, 7i64))","head.call((7i64, n))"))
            fail=sp.run([*cmd,swapped,"--error-format=json"],capture_output=True,text=True)
            codes=[(m.get("code") or {}).get("code") for m in map(json.loads,fail.stderr.splitlines())]
            print("swapped columns",codes,flush=True)
            assert fail.returncode and {"E0277","E0308"}.intersection(codes),fail.stderr[:1100]


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        run(Path(work))
