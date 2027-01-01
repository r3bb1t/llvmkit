"""Run in this directory. Requires the LLVM 22.1.4 binaries in oracle.md."""
from pathlib import Path
import json
import os
import subprocess as sp
import sys
import tempfile
sys.dont_write_bytecode = True
from oracle import check_tools, verify, reject_bad_field


def run(version):
    tc = "+" + version
    sp.run(["rustc", tc, "-V"], check=True)
    check_tools()
    build = sp.run(["cargo", tc, "build", "--locked", "--lib", "--examples",
                    "--message-format=json"], stdout=sp.PIPE, text=True)
    rows = [json.loads(s) for s in build.stdout.splitlines()]
    for r in rows:
        if r["reason"] == "compiler-message" and "refine" in r["package_id"]:
            print(r["message"]["rendered"])
            assert r["message"]["level"] != "warning"
    build.check_returncode()
    artifacts = [r for r in rows if r["reason"] == "compiler-artifact"]
    libs = {r["target"]["name"]:f for r in artifacts for f in r["filenames"] if f.endswith(".rlib")}
    flags = ["-Ldependency="+p for p in sorted({str(Path(f).parent) for r in artifacts for f in r["filenames"]})]
    for name in ["refine","llvmkit_ir"]:
        flags.extend(["--extern",name+"="+libs[name]])
    for row in artifacts:
        if not row["executable"]:
            continue
        exe = row["executable"]
        cases = [[],["0","65"],["6","97"]] if row["target"]["name"] == "width" else [[]]
        text = "".join(sp.check_output([exe,*args], text=True) for args in cases)
        assert text.startswith("; case "), exe
        for piece in text.split("; case ")[1:]:
            name, ir = piece.split("\n",1)
            verify(name, ir)
            if name == "records":
                assert ir.rstrip() == Path("records.ll").read_text().rstrip()
                reject_bad_field(ir)
    with tempfile.TemporaryDirectory() as tmp:
        exe = str(Path(tmp)/"program")
        rust = ["rustc",tc,"--edition=2024","-Dwarnings","-o",exe]
        for source, args in [("production.rs", []), ("../../../record-protected.rs", ["2"])]:
            sp.run([*rust,source,*flags],check=True)
            ir = sp.check_output([exe,*args], text=True)
            verify(Path(source).stem,ir)
            if source == "production.rs":
                print(ir)
        sp.run([*rust,"weak.rs"],check=True)
        sp.run([exe],check=True)
        count = 0
        for spec in sorted(Path("controls").glob("*.json")):
            program = [*rust,str(spec.with_suffix(".rs")),*flags]
            sp.run(program, check=True)
            sp.run([exe],check=True)
            for cfg,(code,needle) in json.loads(spec.read_text()).items():
                r = sp.run([*program,"--cfg",cfg,"--error-format=json"],capture_output=True,text=True)
                errors = [e for e in map(json.loads,r.stderr.splitlines()) if e["level"] == "error"]
                hit = [e for e in errors if (e["code"] or {}).get("code")==code and needle in e["rendered"]]
                assert r.returncode and hit, (cfg,[m["rendered"][:450] for m in errors[:3]])
                print(cfg,code,hit[0]["message"])
                count += 1
        print("Expected rejections",count)


if __name__=="__main__":
    run(sys.argv[1])
