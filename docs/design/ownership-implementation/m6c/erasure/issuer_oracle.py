"""Structural validity and semantic correctness are independent. Run in this lab."""
from pathlib import Path
import os
import subprocess as sp
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "emission/refine"))
from oracle import check_tools, verify

lli = os.environ.get("LLVM_LLI", "lli")
assert "LLVM version 22.1.4" in sp.check_output([lli, "--version"], text=True)
check_tools()
text = sp.check_output(["cargo", "+1.96.0", "run", "--locked", "--example", "issuer_oracle"],
                       text=True)
cases = dict(case.split("\n", 1) for case in text.split("; case ")[1:])
assert cases.keys() == {"addition", "misroute", "legal_reuse", "bad_rule"}
for name, ir in cases.items():
    verify(name, ir)
    assert (" = add " in ir) == (name in {"addition", "misroute"})
    # Inputs are defined and no overflow promises are made. Return an i8 zero-extended
    # to an exit code. Errors cannot silently masquerade as a successful sample.
    samples = []
    for x, other in [(259, 73), (255, 11), (-254, 39)]:
        call = f"""
define i32 @main() {{
  %v = call i8 @low_plus(i64 {x}, i8 {other})
  %status = zext i8 %v to i32
  ret i32 %status
}}
"""
        proc = sp.run([lli, "--force-interpreter", "-"], text=True, input=ir+call,
                      capture_output=True)
        assert not proc.stderr, proc.stderr
        expected = (x + (name != "legal_reuse")) % 256
        observed = {"misroute": other, "bad_rule": x % 256}.get(name, expected)
        assert proc.returncode == observed, (name, proc.returncode, observed)
        assert (expected != observed) == (name in {"misroute", "bad_rule"})
        samples.append((expected, observed))
    print(name, "expected and actual", samples)
