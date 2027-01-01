"""Compile altered copies. Last column compares with the original request."""
from pathlib import Path
from shutil import copytree
import subprocess as sp
import tempfile
import re
import sys

root = Path(__file__).resolve().parent
if len(sys.argv) == 2:
    source = (Path(sys.argv[1])/"include/llvm/IR/Instruction.def").read_text()
    binary = re.findall(r"^HANDLE_BINARY_INST\(\s*\d+,\s*(\w+)", source, re.M)
    listing = (root/"src/instruction.rs").read_text()
    ops = re.findall(r"^            (\w+) \w+ \w+;$", listing, re.M)
    assert len(binary) == 18 and binary + ["ICmp", "FCmp"] == ops, (binary, ops)
    print("Matched 18 binary opcodes in release order and both comparisons.")
# One mutation per trial. Each tuple expects shared, independent, intent in order.
cases = [
    ("control", None, "", "", "true true true"),
    ("wrong stored result", "ir_builder", "ty: <O::Class as Allows<T>>::Out::TY,",
     "ty: T::TY,", "false false false"),
    ("omit second occurrence", "instruction", "self.args.into_iter().enumerate()",
     "self.args.into_iter().enumerate().take(1)", "true false false"),
    ("replace y with x", "ir_builder", "args: [x.0, y.0]", "args: [x.0, x.0]", "true true false"),
    ("wrong opcode", "ir_builder", "self.emit::<Add, T>(x, y, Default::default())",
     "self.emit::<Sub, T>(x, y, Default::default())", "true true false"),
    ("wrong hook", "operator", "Wrap, NoWrap);", "Wrap, Plain);", "true true false"),
    ("wrong flag class", "operator", "property: <$flags as Properties>::CLASS,",
     "property: if matches!(Hook::$hook, Hook::NoWrap) {Property::Exact} else {<$flags as Properties>::CLASS},",
     "true false false"),
    ("wrong registered user", "ir_builder", "push((def, key, ordinal))",
     "push((def, key - 1, ordinal))", "false false true"),
    ("wrong static comparison", "operator", "IntTest, Integer, Predicate", "IntTest, Integer, Same", "E0308"),
    ("wrong property type", "instruction", "Add Wrapping int_add;", "Add Division int_add;", "E0308"),
    ("wrong operand domain", "instruction", "Sub Wrapping int_sub;", "Sub Floating int_sub;", "E0277"),
    ("missing inventory member", "instruction", "Xor Simple xor;", "", "E0408"),
    ("new unreviewed member", "instruction", "Xor Simple xor;", "Xor Simple xor; Future Simple future;", "E0004"),
]
with tempfile.TemporaryDirectory() as base:
    d = Path(base)
    copytree(root/"src", d/"src")
    rust = ["rustc", "+1.96.0", "--edition=2024"]
    lib = str(d/"libcatalog.rlib")
    for label, file, old, new, expected in cases:
        if file:
            path = d/"src"/(file+".rs")
            before = path.read_text()
            assert before.count(old)==1, (file,old)
            path.write_text(before.replace(old,new))
        build = sp.run([*rust, "--crate-name=catalog", "--crate-type=lib",
                        str(d/"src/lib.rs"), "-o", lib], capture_output=True, text=True)
        if file:
            path.write_text(before)
        if expected.startswith("E"):
            assert build.returncode and "error["+expected in build.stderr, (label,build.stderr[:800])
            print(label, build.stderr.split("error[")[1].split("]")[0])
            continue
        assert not build.returncode, build.stderr
        sp.run([*rust, "--extern", "catalog="+lib, str(root/"examples/probe.rs"),
                "-o", str(d/"trial")], check=True)
        actual = sp.check_output([d/"trial"], text=True).strip()
        print(label, actual, flush=True)
        assert actual==expected, (label,actual)
