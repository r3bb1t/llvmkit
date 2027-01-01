"""Use the pinned LLVM suite as an external structural oracle."""
import os
import re
import subprocess as sp

ASSEMBLER = os.environ.get("LLVM_AS", "llvm-as")
OPT = os.environ.get("LLVM_OPT", "opt")


def check_tools():
    for tool in (ASSEMBLER, OPT):
        version = sp.check_output([tool, "--version"], text=True)
        if not re.search(r"LLVM version 22\.1\.4(?:\s|$)", version):
            raise RuntimeError(version)
        print(tool, "LLVM 22.1.4")
    bad = sp.run([ASSEMBLER, "-o", "-", "-"], capture_output=True,
                 input=b"define i64 @bad() { ret i32 0 }")
    assert bad.returncode and b"function result type" in bad.stderr.lower(), bad.stderr
    ir = b"""define i64 @bad(i1 %c) {
entry:
  br i1 %c, label %a, label %b
a:
  %x = add i64 1, 2
  br label %b
b:
  ret i64 %x
}
"""
    data = sp.check_output([ASSEMBLER, "-disable-verify", "-o", "-", "-"], input=ir)
    bad = sp.run([OPT, "-passes=verify", "-disable-output", "-"],
                 input=data, capture_output=True)
    assert bad.returncode and b"does not dominate" in bad.stderr, bad.stderr
    print("Rejected mismatched return and non-dominating use")


def reject_bad_field(ir):
    good = "ptr %v2, i32 0, i32 0, i32 1"
    assert good in ir
    broken = ir.replace(good, "ptr %v2, i32 0, i32 0, i64 1")
    bad = sp.run([ASSEMBLER, "-o", "-", "-"], input=broken.encode(), capture_output=True)
    assert bad.returncode and b"invalid getelementptr indices" in bad.stderr, bad.stderr
    print("Rejected i64 field ordinal in the actual record output")


def verify(name, ir):
    data = sp.check_output([ASSEMBLER, "-o", "-", "-"], input=ir.encode())
    sp.run([OPT, "-passes=verify", "-disable-output", "-"], input=data, check=True)
    print(name, "assembled and verified")


if __name__ == "__main__":
    check_tools()
    verify("positive", "define i64 @good(i64 %x) { ret i64 %x }")
