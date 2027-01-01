"""Break one fact at a time in real discover.rs output. See predicates.md."""
from pathlib import Path
from collections import Counter
import re
import sys
import subprocess as sp
import tempfile

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from check import TOOLCHAIN, compiler, link

# Review tags scoped to discover.rs. Each name is from ../rules.md.
routes = {
    "fixed": """BinaryOperandsTypeMismatch BinaryResultTypeMismatch
        IntegerOpNonIntegerOperand ReturnTypeMismatch EntryBlockHasPredecessors
        PhiIncomingTypeMismatch PhiInvalidResultType CallNonFunction
        CallArgCountMismatch CallArgTypeMismatch SwitchOperandTypeMismatch
        SwitchCaseNotIntegerConstant""",
    "phase": "MisplacedTerminator MissingTerminator PhiNotAtTop",
    "indexed": "PhiPredecessorMismatch AmbiguousPhi",
    "prefix": "SelfReference ForeignFunctionOperand UseBeforeDef",
    "admit": "DuplicateSwitchCase",
}
rules = re.findall(r"^\| \[`(\w+)`\]", (HERE.parent / "rules.md").read_text(), re.M)
named = [rule for group in routes.values() for rule in group.split()]
assert len(set(rules)) == len(rules) == 119
assert set(named) <= set(rules) and len(named) == len(set(named))
print({k: len(v.split()) for k, v in routes.items()}, "outside probe", len(rules) - len(named))

edits = {
    "wrong-operand": ("add i64 %seed, 3", "add i64 %cond, 3"),
    "wrong-kind": ("add i64 %seed, 3", "fadd i64 %seed, 3"),
    "wrong-return": ("ret i64 %b3_2", "ret i1 %cond"),
    "missing-end": ("ret i64 %b3_2", ""),
    "entry-target": ("br label %b1\nb1:", "br i1 %cond, label %entry, label %b1\nb1:"),
    "late-phi": ("%b1_in = phi", "%late = add i64 %seed, 2\n  %b1_in = phi"),
    "wrong-incoming": ("[ %entry_1, %entry ]", "[ %cond, %entry ]"),
    "missing-edge": ("[ %b1_1, %b1 ], [ %b1_1, %b1 ]", "[ %b1_1, %b1 ]"),
    "different-value": ("[ %b1_1, %b1 ], [ %b1_1, %b1 ]", "[ %b1_1, %b1 ], [ 0, %b1 ]"),
    "wrong-edge": ("[ %entry_1, %entry ]", "[ %b1_1, %entry ]"),
    "bypass": ("add i64 %b3_1, 1", "add i64 %b2_1, 1"),
    "self-use": ("add i64 %b3_1, 1", "add i64 %b3_2, 1"),
    "duplicate": ("i64 3, label %b3", "i64 1, label %b3"),
    "key-type": ("i64 3, label %b3", "i32 3, label %b3"),
    "dynamic-case": ("i64 3, label %b3", "i64 %seed, label %b3"),
    "arity": ("call i64 @Odd(i64 %b3_in, i1 %cond)", "call i64 @Odd(i64 %b3_in)"),
    "parameter": ("call i64 @Odd(i64 %b3_in, i1 %cond)", "call i64 @Odd(i64 %b3_in, i64 2)"),
    "explicit-arity": ("call i64 @Odd(i64 %b3_in, i1 %cond)", "call i64 (i64, i1) @Odd(i64 %b3_in)"),
    "explicit-type": ("call i64 @Odd(i64 %b3_in, i1 %cond)", "call i64 (i64, i1) @Odd(i64 %b3_in, i64 2)"),
    "declaration": ("declare i64 @external", "declare internal i64 @external"),
    "wrong-meaning": ("add i64 %seed, 3", "sub i64 %seed, 3"),
    "different-callee": ("call i64 @Odd(", "call i64 @Even("),
}


def mutate(ir, old, new):
    assert ir.count(old) == 1, old
    return ir.replace(old, new)


with tempfile.TemporaryDirectory() as directory:
    binary = Path(directory) / "run"
    sp.run(["rustc", TOOLCHAIN, "-V"], check=True)
    sp.run(compiler(HERE / "discover.rs", binary), check=True)
    base = sp.check_output([binary], text=True).split("; case ")[1].split("\n", 1)[1]
    cases = {"original": base}
    cases.update((k, mutate(base, *edit)) for k, edit in edits.items())
    sp.run(compiler("inspect.rs", binary, *link("llvmkit-asmparser")), check=True)
    report = sp.run([binary], input="".join(f"; case {k}\n{ir}" for k, ir in cases.items()),
                    capture_output=True, text=True, check=True)
    checks = dict(row.split(" ", 1) for row in report.stdout.splitlines())
    assert cases.keys() == checks.keys()
    verify = {"wrong-edge": "UseBeforeDef", "bypass": "UseBeforeDef",
              "self-use": "SelfReference", "entry-target": "EntryBlockHasPredecessors"}
    accepted = {"original", "arity", "parameter", "wrong-meaning", "different-callee"}
    for key, result in checks.items():
        if key in accepted:
            assert result == "accepted", (key, result)
        elif key in verify:
            assert result.startswith("verify ") and "rule: " + verify[key] + "," in result, result
        else:
            assert result.startswith("parse "), (key, result)
        print(key, result[:88])
    print(Counter(v.split()[0] for v in checks.values()))
