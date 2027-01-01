"""Run the explicit merge against unmodified llvmkit-ir, independently of gate.py."""
import json
from pathlib import Path
import subprocess as sp
import tempfile
from prepare import HERE
from cases import check_tools, execute
from oracle import ASSEMBLER


def reject_wrong_source(ir):
    p = sp.run([ASSEMBLER, "-o", "-", "-"], input=ir, capture_output=True)
    assert p.returncode and b"does not dominate" in p.stderr, p.stderr
    print("LLVM rejected the sibling operand on the wrong incoming edge")


if __name__ == "__main__":
    check_tools()
    data = sp.check_output(["cargo", "+1.96.0", "build", "--locked", "--example", "receipt",
                            "--message-format=json"], text=True, cwd=HERE.parent)
    (lib,) = [Path(f) for m in map(json.loads, data.splitlines())
              if m["reason"] == "compiler-artifact" and m["target"]["name"] == "llvmkit_ir"
              for f in m["filenames"] if f.endswith(".rlib")]
    with tempfile.TemporaryDirectory() as work:
        binary = Path(work) / "explicit"
        sp.run(["rustc", "+1.96.0", "--edition=2024", "-Ldependency=" + str(lib.parent),
                "--extern", f"llvmkit_ir={lib}", str(HERE / "examples/manual.rs"),
                "-o", str(binary)], check=True)
        for mode in ("valid", "wrong-source"):
            p = sp.run([binary, mode], capture_output=True, check=True)
            if mode == "valid":
                execute("explicit original", p.stdout, [(1, 5), (2, 9), (3, 12)])
            else:
                assert b"UseBeforeDef" in p.stderr
                print(p.stderr.decode().strip())
                reject_wrong_source(p.stdout)
