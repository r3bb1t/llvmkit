"""Compile external caller controls in pairs. Each uses the real probe library."""
import json
import os
from pathlib import Path
import subprocess as sp
import sys

os.chdir(Path(__file__).resolve().parent)
version = sys.argv[1]
if version not in ("1.96.0", "1.101.0", "stable"):
    raise SystemExit("use 1.96.0, 1.101.0 or stable")
out = Path("target", version).resolve()
os.environ["CARGO_TARGET_DIR"] = str(out)
cargo = ["cargo", "+" + version]
rustc = ["rustc", "+" + version, "--edition=2024"]
sp.run(["rustc", "+" + version, "--version"], check=True)
sp.run(cargo + ["run", "--locked", "--quiet"], check=True)
sp.run(rustc + ["weak.rs", "-o", out / "weak"], check=True)
sp.run([out / "weak"], check=True)
artifacts = sp.check_output(cargo + [
    "build", "--lib", "--locked", "--message-format=json", "--quiet"
], text=True)
rlibs = {record["target"]["name"]: Path(f) for record in map(json.loads, artifacts.splitlines())
         if record["reason"] == "compiler-artifact"
         for f in record["filenames"] if f.endswith(".rlib")}
lib = rlibs["owner_loan_probe"]
dependencies = rlibs["generativity"].parent

# Test the independent shape witness under the same compiler and dependency.
shape = Path("shapes.rs").read_text()
shape_cmd = rustc + ["--extern", f"generativity={rlibs['generativity']}"]
sp.run(shape_cmd + ["-Dwarnings", "shapes.rs", "-o", out / "shapes"], check=True)
sp.run([out / "shapes"], check=True)
for label, change, reason in [
    ("other_shape", "reuse(true, x, z)", "E0716"),
    ("unclassified", "reuse(true, a, wide)", "E0308"),
    ("forge_pair", "Pair::retain(x, z)", "E0716"),
]:
    variant = shape.replace("reuse(true, x, y)", change)
    assert variant != shape
    source = out / (label + ".rs")
    source.write_text(variant)
    failure = sp.run(shape_cmd + ["--emit=metadata", "--out-dir", out, source],
                     capture_output=True, text=True)
    if not failure.returncode or f"error[{reason}]" not in failure.stderr:
        raise SystemExit(f"{label} unexpected outcome {failure.stderr}")
    print("PASS", label, reason)

start = """#![forbid(unsafe_code)]
use owner_loan_probe::*;
fn main() -> Result<()> {
    let mut g = Graph::new()?;
    let mut h = Graph::new()?;
    let mut a = g.block()?;
    let mut b = g.block()?;
    let mut c = h.block()?;
"""
bound = """    make_guard!(first);
    make_guard!(second);
    let mut s = g.bind(first);
    let mut t = h.bind(second);
    let mut left = s.writer(&mut a)?;
    let mut right = t.writer(&mut c)?;
    let x = left.parameter();
    let y = right.parameter();
"""
end = "\n    Ok(())\n}\n"
pairs = {
    "swap": (bound, "std::mem::swap(&mut a, &mut b);",
             "std::mem::swap(&mut left, &mut right);", {"E0716"}),
    "mix": (bound, "right.int_add(y, y)?;", "right.int_add(x, y)?;", {"E0716"}),
    "replacement": (bound, "let _other = right;", "left = right; left.int_add(x, x)?;", {"E0716"}),
    "cross_block": (bound, "let id = x.id(); let next = s.writer(&mut b)?; let _ = next.admit(id);",
                    "let mut next = s.writer(&mut b)?; next.int_add(x, x)?;", {"E0499"}),
    "two_writers": (bound, "left.int_add(x, x)?; let next = s.writer(&mut b)?;",
                    "let next = s.writer(&mut b)?; left.int_add(x, x)?;", {"E0499"}),
    "two_bindings": (bound, "left.int_add(x, x)?; make_guard!(k); let again = g.bind(k);",
                     "make_guard!(k); let again = g.bind(k); left.int_add(x, x)?;", {"E0499"}),
    "reused_guard": ("make_guard!(key); let one = g.bind(key);",
                     "make_guard!(other); let two = h.bind(other);", "let two = h.bind(key);", {"E0382"}),
    "scope": ("", "let id = g.with_writer(&mut a, |w| Ok(w.parameter().id()))?;",
              "let leak = g.with_writer(&mut a, |w| Ok(w.parameter()))?;", {"lifetime"}),
    "nested": (bound, "left.with_position(|w| w.int_add(x, x))?;",
               "left.with_position(|w| w.int_add(y, y))?;", {"E0716"}),
}
for name, (setup, good, bad, expected) in pairs.items():
    for valid, body in [(True, good), (False, bad)]:
        path = out / (name + ("_ok.rs" if valid else "_fail.rs"))
        path.write_text(start + setup + "\n    " + body + end)
        result = sp.run(rustc + [path, "--out-dir", out, "--emit=metadata",
                        "--error-format=json", "--extern", f"owner_loan_probe={lib}",
                        "-L", f"dependency={dependencies}"], capture_output=True, text=True)
        errors = [d for d in map(json.loads, result.stderr.splitlines()) if d["level"] == "error"]
        codes = {d["code"]["code"] for d in errors if d.get("code")}
        if any("lifetime may not live long enough" in d["message"] for d in errors):
            codes.add("lifetime")
        if valid != (result.returncode == 0) or (not valid and not expected.intersection(codes)):
            raise SystemExit(f"{path.name} {codes}\n" + "".join(e["rendered"] for e in errors))
        if not valid:
            print("PASS", name, sorted(codes))
