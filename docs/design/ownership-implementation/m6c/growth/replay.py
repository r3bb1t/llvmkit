"""Execute production-generated LLVM IR, including expected wrong-answer controls."""
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
LAB = HERE.parent / "erasure"
sys.path.insert(0, str(HERE.parent / "emission/refine"))
from oracle import ASSEMBLER, OPT, check_tools

LLI = os.environ.get("LLVM_LLI", "lli")
ORDER = os.environ.get("LLVM_USELISTORDER", "verify-uselistorder")


def run(example, *args):
    return sp.check_output(["cargo", "+1.96.0", "run", "--quiet", "--locked",
                            "--example", example, "--", *map(str, args)], cwd=LAB)


def execute(label, ir, cases):
    with tempfile.TemporaryDirectory() as tmp:
        bitcode = Path(tmp) / "billing.bc"
        sp.run([ASSEMBLER, "-o", bitcode, "-"], input=ir, check=True)
        sp.run([ORDER, bitcode], check=True, stdout=sp.DEVNULL)
        results = []
        for passes in ["verify", "default<O2>,verify"]:
            out = Path(tmp) / "out.bc"
            sp.run([OPT, "-passes=" + passes, bitcode, "-o", out], check=True)
            actual = []
            for argc, expected in cases:
                # The program receives argc, including the module name.
                p = sp.run([LLI, out, *(["item"] * (argc - 1))], capture_output=True, timeout=15)
                assert not p.stderr and p.returncode == expected, (label, passes, argc, p, ir)
                actual.append(p.returncode)
            results.append(actual)
        print(label, "raw and O2", results, flush=True)


def seal():
    normal = run("seal_scope")
    fork = run("seal_scope", "fork")
    assert b"phi i32" in normal and b"ret i32 42" in fork
    execute("one owner", normal, [(1, 42), (2, 43)])
    execute("stale writer (incorrect)", fork, [(1, 42), (2, 42)])


if __name__ == "__main__":
    check_tools()
    for tool in (LLI, ORDER):
        assert b"LLVM version 22.1.4" in sp.check_output([tool, "--version"])
    seal()
