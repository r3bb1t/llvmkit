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


def billing():
    # Absolute prices 42 and 43, two line charges of price+1, three
    # surcharges of argc. Hand-evaluated cases, independent of the IR.
    prices = [(1, 89), (2, 94), (3, 97), (4, 100)]
    for mode, bits, late, expected in [
        ("library", 37, 43, prices),
        ("custom", 137, 43, prices),
        ("interrupt", 37, 43, prices),
        ("decline", 37, 43, prices),
        ("library", 37, 42, [(1, 89), (2, 92), (3, 95), (4, 98)]),
        ("wrong", 37, 43, [(1, 47), (2, 51)]),
    ]:
        ir = run("billing", mode, bits, late)
        assert b"folded_price" not in ir
        assert (b"%identity = add" in ir) == (mode == "decline")
        assert (b"%rate = phi i32" in ir) == (b"%second_line = add" in ir) == (late != 42)
        assert ir.count(f" = add i{bits} ".encode()) == 3
        assert b"%first_line = add i32" in ir
        assert b"alloca %Record, i32 4" in ir and b"getelementptr %Line" in ir
        assert ir.count(b"load i32") == ir.count(b"store i32") == 2
        execute(f"{mode} i{bits} late={late}", ir, expected)


if __name__ == "__main__":
    check_tools()
    for tool in (LLI, ORDER):
        assert b"LLVM version 22.1.4" in sp.check_output([tool, "--version"])
    seal()
    billing()
