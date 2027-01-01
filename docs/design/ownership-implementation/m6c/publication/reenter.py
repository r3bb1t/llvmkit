"""Compile an optimized downstream caller of the unchanged dependency."""
import json
from laboratory import HERE, Path, lab, sp, tempfile


def run(tmp):
    artifacts = sp.check_output(["cargo", "+1.96.0", "build", "--locked", "--lib",
                                 "--message-format=json"], cwd=HERE.parent/"functions", text=True)
    lib = next(Path(f) for m in map(json.loads, artifacts.splitlines())
               if m["reason"] == "compiler-artifact" and m["target"]["name"] == "llvmkit_ir"
               for f in m["filenames"] if f.endswith(".rlib"))
    sp.run(["rustc", "+1.96.0", "--edition=2024", "-O", "-C", "overflow-checks=yes",
            "--extern", f"llvmkit_ir={lib}", "-Ldependency=" + str(lib.parent),
            "--emit=llvm-ir,link", "--out-dir", tmp, HERE / "reenter.rs"], check=True)
    assembly = (tmp / "reenter.ll").read_text()
    for symbol in ("int_binop_outcome", "append_admitted_value", "begin_publication", "resume_unwind"):
        print(symbol, assembly.count(symbol))
    text = sp.check_output([tmp / "reenter"])
    print(text.decode())
    lab.execute("actual names", text, [(x, x+45) for x in (1, 2, 9, 17)])


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    lab.tools()
    with tempfile.TemporaryDirectory() as work:
        run(Path(work))
