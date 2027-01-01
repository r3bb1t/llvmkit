"""Irregular operand role and multiplicity tests. Run in catalog/."""
from pathlib import Path
import os
import subprocess as sp
import sys
import tempfile

sys.path.insert(0,str(Path(__file__).resolve().parents[2]/"emission/refine"))
from oracle import ASSEMBLER, check_tools, verify

llvm = Path(sys.argv[1])
order = os.environ.get("LLVM_USELISTORDER","verify-uselistorder")
check_tools()
assert b"LLVM version 22.1.4" in sp.check_output([order,"--version"])
fixture = Path("occurrences.ll")
for path in [llvm/"test/Assembler/2003-05-15-SwitchBug.ll", fixture]:
    verify(path.name, path.read_text())
    sp.run([order,path],check=True,stdout=sp.DEVNULL)

ir = fixture.read_text()
for old,new,diagnostic in [
    (", [ %y, %dispatch ]","", "PHINode should have one entry"),
    ("[ %y, %dispatch ]","[ %x, %dispatch ]","PHI node has multiple entries"),
    ("i32 2, label","i32 1, label","duplicate case value"),
]:
    bad = sp.run([ASSEMBLER,"-o","-","-"],input=ir.replace(old,new,1).encode(),capture_output=True)
    assert bad.returncode and diagnostic in bad.stderr.decode(),bad.stderr
    print("LLVM rejected",diagnostic)

with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp)/"layout"
    trial = Path(tmp)/"layout.rs"
    src = Path("structural.rs").read_text()
    for old,new in [
        ("",""),
        ("put(Successor(1, no));","put(Successor(0, no));"),
        ("put(Successor(i + 1, dest));","if i==0 { put(Successor(i + 1, dest)); }"),
        ("put(Incoming(i, word, pred));","put(Incoming(i, word, pred)); put(Successor(i, pred));"),
        ("put(Bundle(b, i, arg));","put(Bundle(b, 0, arg)); let _ = i;"),
    ]:
        if old:
            assert src.count(old)==1
        trial.write_text(src.replace(old,new))
        sp.run(["rustc","+1.96.0","--edition=2024","-Dwarnings",trial,"-o",out],check=True)
        p = sp.run([out],capture_output=True)
        if old:
            assert p.returncode and b"assertion" in p.stderr,p.stderr
            print("layout rejected",new)
        else:
            p.check_returncode()
            print("five expected layouts matched")
