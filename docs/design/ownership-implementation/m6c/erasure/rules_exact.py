"""Inspect owner-relative equality on real LLVMKit values. See UPSTREAM.md."""
from pathlib import Path
import subprocess as sp
import json
import tempfile
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "emission/refine"))
from oracle import check_tools, verify

source = Path("examples/exact_rules.rs").read_text()
check_tools()
data = sp.check_output(["cargo", "+1.96.0", "build", "--locked", "--example", "exact_rules",
                        "--message-format=json"], text=True)
lib, = (Path(f) for row in map(json.loads, data.splitlines())
        if row["reason"] == "compiler-artifact" and row["target"]["name"] == "llvmkit_ir"
        for f in row["filenames"] if f.endswith(".rlib"))

with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp)/"trial.rs"
    binary = Path(tmp)/"probe"
    cmd = ["rustc", "+1.96.0", "--edition=2024", "-Ldependency="+str(lib.parent),
           "--extern", "llvmkit_ir="+str(lib), str(path), "-o", str(binary)]
    path.write_text(source)
    sp.run(cmd + ["-Dwarnings"], check=True)
    text = sp.check_output([binary], text=True)
    assert text.count("add i37") == text.count("add i11") == 3
    verify("nested", text)
    for title, old, new in [
        ("different operands", "steps(&b, x, y)", "steps(&b, x, q)"),
        ("different result", "sum.keep(y)", "small.keep(y)"),
        ("same type but independent", "narrow.open(&b, |p, q|", "wide.open(&b, |p, q|"),
        ("escape", "let status = combined.open", "let _ = combined.open(&b, |x,_| x); let status = combined.open"),
        ("private payload", "saved = wide_out;", "let _ = wide_out.0; saved = wide_out;"),
    ]:
        assert source.count(old) == 1
        changed = source.replace(old, new)
        if title == "same type but independent":
            changed = changed.replace("steps(&b, x, y)", "steps(&b, x, q)")
        path.write_text(changed)
        run = sp.run(cmd + ["--emit=metadata", "--error-format=json"], capture_output=True, text=True)
        errors = [x for x in map(json.loads, run.stderr.splitlines()) if x["level"] == "error"]
        summary = [((x.get("code") or {}).get("code"), x["message"]) for x in errors]
        print(title, summary[:2])
        assert run.returncode and any(
            (code == "E0616" if title == "private payload" else
             code == "E0521" or "lifetime may not live long enough" in message)
            for code, message in summary), summary
    # Change only the private issuer. Both endpoints stay live and owner-correct.
    # The malformed package compiles, then a real arithmetic request exposes it.
    mark = "pub fn keep(self, y: Self) -> Group {"
    changed = source.replace(mark, """pub fn corrupt(mut self, donor: Self) -> Self {
            self.0 = donor.0;
            self
        }
        """ + mark).replace("sum.keep(y)", "sum.corrupt(small).keep(y)")
    path.write_text(changed)
    typed = sp.run(cmd + ["--emit=metadata"], capture_output=True, text=True)
    assert typed.returncode and "E0521" in typed.stderr, typed.stderr
    print("same-privacy typed donation rejected E0521")
    # Now explicitly access a raw field with unrelated lifetime at representation visibility.
    changed = changed.replace("donor: Self", "donor: Term<'_>").replace(
        "saved = wide_out;", "saved = wide_out; saved.open(&b, |x,y| x.plus(&b,y).map(|_| ()))??;")
    path.write_text(changed)
    sp.run(cmd, check=True)
    run = sp.run([binary], capture_output=True, text=True)
    print("issuer control", run.stderr[:230])
    assert run.returncode and "OperandTypesDiffer" in run.stderr and "panicked" not in run.stderr
