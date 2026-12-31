"""Use the real llvmkit library and the existing owner-loan probe's guard."""
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

here = Path(__file__).resolve().parent
root = next(p for p in here.parents if (p / "crates/llvmkit-ir").is_dir())
if len(sys.argv) != 2 or sys.argv[1] not in ("1.96.0", "1.101.0", "stable"):
    raise SystemExit("use check.py 1.96.0, check.py 1.101.0 or check.py stable")
toolchain = "+" + sys.argv[1]
sp.run(["rustc", toolchain, "--version"], check=True)


def build(package, manifest):
    out = sp.check_output([
        "cargo", toolchain, "build", "--lib", "--locked", "--quiet",
        "--manifest-path", manifest, "-p", package, "--message-format=json",
    ], text=True, cwd=root)
    return {r["target"]["name"]: Path(f) for r in map(json.loads, out.splitlines())
            if r["reason"] == "compiler-artifact" for f in r["filenames"]
            if f.endswith((".rlib", ".so", ".dylib", ".dll"))}


libraries = build("llvmkit-ir", root / "Cargo.toml")
ir = libraries["llvmkit_ir"]
guard = build("owner-loan-probe", here.parent / "owner-loan-probe/Cargo.toml")["generativity"]
rustc = ["rustc", toolchain, "--edition=2024", "--extern", f"llvmkit_ir={ir}",
         "--extern", f"generativity={guard}"]
for folder in sorted({path.parent for path in libraries.values()}):
    rustc += ["-L", f"dependency={folder}"]
source = (here / "main.rs").read_text()


def reject(name, program, reason, output):
    result = sp.run(rustc + ["--crate-name", name, "--emit=metadata", "--out-dir", output, "-"],
                    input=program, capture_output=True, text=True)
    if result.returncode == 0 or reason not in result.stderr:
        raise SystemExit(f"{name}: unexpected outcome\n{result.stderr}")
    print("PASS", name, reason)


with tempfile.TemporaryDirectory() as work:
    binary = Path(work) / "caller"
    sp.run(rustc + ["-Dwarnings", here / "main.rs", "-o", binary], check=True)
    sp.run([binary], check=True)

    for name, reason in [
        ("cross_named_brand_id_view", "E0277"),
        ("cross_module_metadata_attachment", "E0308"),
        ("cross_module_value_brand", "E0277"),
        ("dyn_brand_is_not_unique", "E0277"),
        ("position_at_end_needs_a_unique_brand", "E0277"),
        ("field_read_on_dyn_brand", "E0277"),
        ("availability_requires_its_position", "E0521"),
        ("available_cannot_escape", "lifetime may not live long enough"),
    ]:
        case = root / "crates/llvmkit-ir/tests/compile_fail" / (name + ".rs")
        reject(name, case.read_text(), reason, work)

    for name, good, bad, reason in [
        ("named_map", "table.insert(1, rebuilt)", "table.insert(1, original)", "E0308"),
        ("role_read", "output.inspect(&output_id)?", "output.inspect(&input_id)?", "E0308"),
        ("role_map", 'results.insert(1, output.emit("third")?)', "results.insert(1, input_id)", "E0308"),
        ("local_read", "right.inspect(&other)?", "right.inspect(&saved)?", "E0716"),
        ("local_collection", "right.inspect(&other)?", "let _jobs = vec![left, right]", "E0716"),
        ("local_static", "left.inspect(&saved)?", "require_static(&saved)", "E0716"),
        ("role_forge", "left.inspect(&saved)?",
         "labeled::role::<labeled::Local<'_>>()?.inspect(&saved)?", "E0308"),
        ("guard_reuse", "let mut right = labeled::local(second)?",
         "let mut right = labeled::local(first)?", "E0382"),
        ("scoped_read", "inner.inspect(&own)", "inner.inspect(&retained)", "E0521"),
        ("scope_escape", "outer.inspect(&retained)", "Ok(retained)", "lifetime may not live long enough"),
    ]:
        assert source.count(good) == 1
        reject(name, source.replace(good, bad), reason, work)
