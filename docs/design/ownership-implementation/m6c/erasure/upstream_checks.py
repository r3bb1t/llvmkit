"""Run unmodified LLVM 22.1.4 subsets. Pass llvm-project's llvm/ directory."""
from pathlib import Path
import subprocess as sp
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "emission/refine"))
from oracle import ASSEMBLER, OPT, check_tools, verify

check_tools()
tree = Path(sys.argv[1])
for name in ("invalid_cast", "invalid_cast2", "invalid_cast3", "invalid_cast4"):
    fixture = tree / f"test/Assembler/{name}.ll"
    message = fixture.read_text().split("; CHECK: ")[1].splitlines()[0]
    run = sp.run([ASSEMBLER, "-disable-output", "-"], input=fixture.read_bytes(), capture_output=True)
    assert run.returncode > 0 and message.encode() in run.stderr, run.stderr
    print(fixture.name, message)
for name in ("token5", "token6", "tokenlike5", "tokenlike6", "unsized-types-alloca"):
    fixture = tree / f"test/Verifier/{name}.ll"
    message = fixture.read_text().split("; CHECK: ")[1].splitlines()[0]
    command = [OPT, "-passes=verify"] if "alloca" in name else [ASSEMBLER]
    run = sp.run([*command, "-disable-output", "-"], input=fixture.read_bytes(), capture_output=True)
    assert run.returncode and message.encode() in run.stderr, run.stderr
    print(fixture.name, message)
verify("one fixed pointer lane", (tree / "test/Verifier/bitcast-vector-pointer-pos.ll").read_text())
for count in (1, 4, 9):
    ir = sp.check_output(["cargo", "+1.96.0", "run", "--locked", "--example", "shapes", "--", str(count)], text=True)
    verify(f"vectors with minimum {count}", ir)
