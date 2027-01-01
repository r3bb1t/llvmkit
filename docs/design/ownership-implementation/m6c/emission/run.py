"""From this directory run python3 run.py 1.96.0, then python3 run.py stable.
Only the separate example crate builds here. The previous independent reader
consumes serialized text from external callers. See README for scope.
"""
from pathlib import Path
import json
import os
import subprocess as sp
import sys
import tempfile

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
LAB = HERE / "lab"
sys.path.insert(0, str(HERE.parent / "validity"))
from check import TOOLCHAIN, compiler, link

def artifact(rows, target):
    libraries = {Path(filename) for row in rows if row["target"]["name"] == target
                 for filename in row["filenames"] if filename.endswith(".rlib")}
    result, = libraries
    return result

def run():
    sp.run(["rustc", TOOLCHAIN, "-V"],check=True)
    env = dict(os.environ)
    if "EMISSION_TARGET" in env:
        env["CARGO_TARGET_DIR"] = env["EMISSION_TARGET"]
    output = sp.run(["cargo",TOOLCHAIN,"build","--lib","--examples",
                     "--locked","--message-format=json"], cwd=LAB,env=env,text=True,stdout=sp.PIPE)
    messages = list(map(json.loads, output.stdout.splitlines()))
    for row in messages:
        if row["reason"] == "compiler-message" and "emission" in row["package_id"]:
            print(row["message"]["rendered"],file=sys.stderr)
            assert row["message"]["level"] != "warning"
    output.check_returncode()
    rows = [row for row in messages if row["reason"] == "compiler-artifact"]
    library = artifact(rows, "emission")
    paths = sorted({str(Path(f).parent) for r in rows for f in r["filenames"]})
    binaries = {row["target"]["name"]:row["executable"] for row in rows if row["executable"]}
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "run"
        maps = sorted((HERE / "controls").glob("*.json"))
        count = 0
        # The real derive's array restriction is separate from the experiment's
        # closed set of layouts. Reproduce it without the lab layout trait.
        bad = Path(tmp) / "array.rs"
        bad.write_text("fn main(){fn require<T:llvmkit_ir::IrField>(){} require::<[emission::Record;4]>();}")
        result = sp.run(compiler(bad,out,"--extern","emission="+str(library),
            "--extern","llvmkit_ir="+str(artifact(rows,"llvmkit_ir")),
            *["-Ldependency="+path for path in paths]),text=True,capture_output=True)
        assert result.returncode and "E0277" in result.stderr and "IrField" in result.stderr, result.stderr
        print("array of records rejected by the actual IrField bound")
        original = HERE.parents[1] / "record-protected.rs"
        sp.run(compiler(original, out, "--extern","llvmkit_ir="+str(artifact(rows,"llvmkit_ir")),
            *["-Ldependency="+path for path in paths]),check=True)
        actual = sp.check_output([out, "2"],text=True)
        assert actual.count("add i64 ") == 2 and "ret i64" in actual
        print("production Record loop passed")
        count += 1
        for mapping in maps:
            for name, (code, subject) in json.loads(mapping.read_text()).items():
                src = mapping.with_suffix(".rs")
                result = sp.run(compiler(src, out, "--extern", "emission="+str(library),
                    *["-Ldependency="+path for path in paths],
                    "--cfg", name, "--error-format=json"),
                    text=True,capture_output=True)
                errors = [m for m in map(json.loads,result.stderr.splitlines()) if m.get("code")]
                assert result.returncode and any(m["code"]["code"] == code and
                    subject in m["rendered"] for m in errors), (name, [e['rendered'][:600] for e in errors])
                print(name,code,next(e["message"] for e in errors if e["code"]["code"]==code))
                count += 1
        print("Rejected",count)
        texts = []
        for name,exe in sorted(binaries.items()):
            text = sp.check_output([exe],text=True)
            if text:
                assert text.startswith("; case "), name
                texts.append(text)
            print(name,"passed")
        sp.run(compiler("read.rs",out,*link("llvmkit-asmparser")),check=True)
        sp.run([out],input="".join(texts),text=True,check=True)

if __name__ == "__main__":
    run()
