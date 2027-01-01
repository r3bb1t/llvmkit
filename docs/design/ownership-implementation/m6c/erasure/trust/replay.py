"""Real Rust folder mutation. See ../UPSTREAM.md for the Rust-only controls."""
from pathlib import Path
import json
import subprocess as sp
import sys
import tempfile

root = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(root.parent/"emission/refine"))
from oracle import check_tools, verify, OPT

check_tools()
llvm = Path(sys.argv[1])
ref = sp.check_output([OPT,"-passes=instsimplify,verify","-S","-o","-",
                       llvm/"test/Transforms/InstSimplify/cast.ll"],text=True)
assert "ret i1 %V" in ref.split("@test1(")[1].split("}")[0]
data = sp.check_output(["cargo","+1.96.0","build","--locked","--example","replacements",
                        "--message-format=json"],cwd=root,text=True)
lib, = (Path(f) for row in map(json.loads,data.splitlines())
        if row["reason"]=="compiler-artifact" and row["target"]["name"]=="llvmkit_ir"
        for f in row["filenames"] if f.endswith(".rlib"))


def once(text,old,new):
    assert text.count(old)==1,old
    return text.replace(old,new)


# The upstream inverse does not have a malicious Rust folder or a second
# admissible bool. Exercise both, holding the real emitted zext fixed.
src = (root/"examples/replacements.rs").read_text()
src = once(src,"(bool, i32), _>","(bool, i32, bool), _>")
src = once(src,"let (original, other)","let (original, other, decoy)")
src = once(src,"assert_eq!(recovered, original.id());",
           "assert_eq!(recovered == original.id(), EXPECT_ORIGINAL);")
src = once(src,"let rule = Extension { original, extended };",
           "let rule = Extension { original: SOURCE, extended };")
with tempfile.TemporaryDirectory() as tmp:
    path, executable = Path(tmp)/"candidate.rs", Path(tmp)/"run"
    for case,source,truth in [("inverse","original","true"),("unrelated","decoy","false")]:
        path.write_text(once(once(src,"SOURCE",source),"EXPECT_ORIGINAL",truth).replace(
            "let entry = f.append","let _ = decoy;\n        let entry = f.append"))
        sp.run(["rustc","+1.96.0","--edition=2024","-Dwarnings","-Ldependency="+str(lib.parent),
                "--extern","llvmkit_ir="+str(lib),path,"-o",executable],check=True)
        ir = sp.check_output([executable],text=True)
        verify(case,ir)
        # Optimize all four concrete calls to the Rust-produced IR. The extra
        # wrapper only observes the result. It does not choose the substitution.
        mismatches = 0
        for a,b in [(0,0),(0,1),(1,0),(1,1)]:
            probe = ir+f"""
define i1 @probe() {{
  %answer = call i1 @recover(i1 {a}, i32 0, i1 {b})
  ret i1 %answer
}}
"""
            reduced = sp.check_output([OPT,"-passes=default<O2>,verify","-S","-o","-","-"],
                                      input=probe,text=True)
            out = reduced.split("@probe()")[1].split("}")[0]
            assert "ret i1 "+("true" if (a if case=="inverse" else b) else "false") in out,out
            mismatches += ("ret i1 true" in out) != bool(a)
        print(case, mismatches,"wrong answers in 4")
        assert mismatches==(0 if case=="inverse" else 2)

# Same input types and arithmetic, different observable exception behaviour.
for file, expectations in [
    ("floating-point-arithmetic.ll", {"fadd_x_n0":"ret float %a"}),
    ("strictfp-fadd.ll", {"fadd_x_n0_defaultenv":"ret float %a",
                          "fadd_x_n0_ebmaytrap":'!"fpexcept.maytrap"',
                          "fadd_x_n0_ebstrict":'!"fpexcept.strict"'}),
]:
    text = sp.check_output([OPT,"-passes=instsimplify,verify","-S","-o","-",
                            llvm/"test/Transforms/InstSimplify"/file],text=True)
    for name,expected in expectations.items():
        body = text.split("@"+name+"(")[1].split("}")[0]
        assert expected in body,body
        if expected.startswith("!"):
            assert "call float @llvm.experimental.constrained.fadd.f32" in body and "ret float %ret" in body
        print(file,name,expected)

# The original common_sub_operand is the independent expectation. The paired
# swap changes both calls and still computes x. Check structure separately.
add = sp.check_output([OPT,"-passes=instsimplify,verify","-S","-o","-",
                       llvm/"test/Transforms/InstSimplify/add.ll"],text=True)
assert "ret i32 %X" in add.split("@common_sub_operand(")[1].split("}")[0]
sample = (root/"trust/arithmetic.rs").read_text()
with tempfile.TemporaryDirectory() as tmp:
    path, executable = Path(tmp)/"routes.rs", Path(tmp)/"routes"
    for label,first,last,simplifies in [
        ("reference","sub","add",True),
        ("wrong add","sub","sub",False),
        ("wrong sub","add","add",False),
        ("both interchanged","add","sub",True),
    ]:
        program = once(sample,'b.int_sub(x, y, "Z")',f'b.int_{first}(x, y, "Z")')
        program = once(program,'b.int_add(diff, y, "Q")',f'b.int_{last}(diff, y, "Q")')
        path.write_text(program)
        sp.run(["rustc","+1.96.0","--edition=2024","-Dwarnings","-Ldependency="+str(lib.parent),
                "--extern","llvmkit_ir="+str(lib),path,"-o",executable],check=True)
        ir = sp.check_output([executable],text=True)
        verify(label,ir)
        assert "%add = add i32 1, 2" in ir
        route = "%Z = sub i32 %0, %1" in ir and "%Q = add i32 %Z, %1" in ir
        assert route==(label=="reference")
        reduced = sp.check_output([OPT,"-passes=instsimplify,verify","-S","-o","-","-"],
                                  input=ir,text=True)
        body = reduced.split("@common_sub_operand(")[1].split("}")[0]
        returns_x = "ret i32 %0" in body
        assert returns_x==simplifies,body
        print(label,"right route:",route,"simplifies to x:",returns_x)
