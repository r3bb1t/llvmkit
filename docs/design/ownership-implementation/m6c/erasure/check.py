"""Research only. Run from this directory. See UPSTREAM.md for origins."""
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "emission/refine"))
from oracle import check_tools, verify

tc = "+" + (sys.argv[1] if len(sys.argv) > 1 else "1.96.0")
sp.run(["rustc", tc, "-Vv"], check=True)
check_tools()
report = sp.run(["cargo", tc, "build", "--locked", "--lib", "--examples",
                 "--message-format=json"], stdout=sp.PIPE, text=True)
libs, programs = {}, {}
for row in map(json.loads, report.stdout.splitlines()):
    if row["reason"] == "compiler-message":
        print(row["message"]["rendered"])
        assert row["message"]["level"] != "warning"
    if row["reason"] == "compiler-artifact":
        name = row["target"]["name"]
        if name == "refine":
            assert "roots" in row["features"] and "legacy-claim" not in row["features"]
        for file in row["filenames"]:
            if file.endswith(".rlib"):
                libs[name] = file
        if row["executable"]:
            programs[name] = row["executable"]
report.check_returncode()
assert {"graph", "baseline", "arguments", "frontend", "types", "owner", "registers", "bytes",
        "domain", "identity", "reuse", "shapes", "roles", "casts", "retain"} <= programs.keys()
for name, program in sorted(programs.items()):
    text = sp.check_output([program], text=True)
    if name == "graph":
        verify(name, text)
    elif text.startswith("; case "):
        for item in text.split("; case ")[1:]:
            case, ir = item.split("\n", 1)
            verify(case, ir)
    else:
        assert not text, text
    print("ok", name)


def controls(tmp):
    rust = ["rustc", tc, "--edition=2024", "--out-dir", tmp, "-Dwarnings"]
    sp.run([*rust, "--crate-name=issuer", "--crate-type=lib", "private.rs"], check=True)
    sp.run([*rust, "supertrait.rs", "--extern", f"issuer={tmp}/libissuer.rlib"], check=True)
    sp.run([tmp + "/supertrait"], check=True)
    flags = ["-Ldependency=" + str(p) for p in {Path(lib).parent for lib in libs.values()}]
    for name in ("precision", "llvmkit_ir", "roots", "refine"):
        flags.extend(["--extern", name + "=" + libs[name]])
    for source in sorted(Path("examples").glob("*.rs")):
        sp.run([*rust, *flags, "--emit=metadata", str(source)], check=True)
    import cast_checks
    cast_checks.run(Path(tmp), rust, flags)
    import measure
    measure.measure(Path(tmp), rust, flags)
    import internal
    internal.inspect(Path(tmp), rust, flags)
    for spec in sorted(Path("controls").glob("*.json")):
        source = Path("examples", spec.stem + ".rs").read_text()
        for title, old, new, code, part in json.loads(spec.read_text()):
            assert source.count(old) == 1, (title, old)
            path = Path(tmp, "attempt.rs")
            path.write_text(source.replace(old, new))
            result = sp.run([*rust, *flags, "--emit=metadata", "--error-format=json", str(path)],
                            capture_output=True, text=True)
            errors = [e for e in map(json.loads, result.stderr.splitlines())
                      if e["level"] == "error"]
            codes = [(e.get("code") or {}).get("code") for e in errors]
            def intended(error):
                if code == "lifetime":
                    return error["message"] == "lifetime may not live long enough"
                return (error.get("code") or {}).get("code") == code
            assert result.returncode and "E0463" not in codes and any(
                intended(e) and part in e["rendered"] for e in errors
            ), (title, result.stderr[:1800])
            print("rejected", title, code, part)


with tempfile.TemporaryDirectory() as directory:
    controls(directory)
