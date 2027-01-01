"""Check the release hook inventory and replay upstream regression inputs."""
import re
import subprocess as sp
from collections import Counter
from pathlib import Path
import sys

root = Path(sys.argv[1])
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "emission/refine"))
from oracle import check_tools, verify, OPT
check_tools()
include = root / "include/llvm"
hooks = set("""FoldBinOp FoldExactBinOp FoldNoWrapBinOp FoldBinOpFMF FoldUnOpFMF FoldCmp
FoldGEP FoldSelect FoldExtractValue FoldInsertValue FoldExtractElement FoldInsertElement
FoldShuffleVector FoldCast FoldBinaryIntrinsic CreatePointerCast CreatePointerBitCastOrAddrSpaceCast""".split())
for name in ("IR/IRBuilderFolder", "IR/ConstantFolder", "IR/NoFolder",
             "Analysis/TargetFolder", "Analysis/InstSimplifyFolder"):
    header = (include/(name + ".h")).read_text()
    found = re.findall(r"\b(?:Value|Constant|Instruction)\s*\*\s*(\w+)\s*\(", header)
    if name == "Analysis/TargetFolder":
        found = [n for n in found if n != "Fold"]
    assert set(found) == hooks, (name, set(found)^hooks)
    print(name, len(found), "hook definitions")
builder = (include/"IR/IRBuilder.h").read_text()+"\n"+(root/"lib/IR/IRBuilder.cpp").read_text()
calls = Counter(re.findall(r"\bFolder\.(\w+)\s*\(",builder))
assert set(calls) == hooks, set(calls)^hooks
print("release builder references", sorted(calls.items()))
assert re.search(r"CreateBinOp\(Instruction::BinaryOps[\s\S]{1,450}?Folder\.FoldBinOp\(Opc",builder)
specs = {
    "cast.ll": {"test1":"ret i1 %V"},
    "2011-09-05-InsertExtractValue.ll":{"test3":"ret i32 %a","test5":"ret i32 poison"},
    "extract-element.ll": {
        "vec_extract_out_of_bounds":"ret i129 poison",
        "vec_extract_in_bounds":"extractelement <3 x i129> %a, i129 2",
        "extract_element_splat_constant_vector_variable_index":"ret float 2.000000e+00",
        "extractelement_splat_variable_index":"ret i32 %v",
    },
}
for file, functions in specs.items():
    fixture = root / "test/Transforms/InstSimplify" / file
    ir = sp.check_output([OPT, "-passes=instsimplify,verify", "-S", str(fixture), "-o", "-"], text=True)
    for fn, pattern in functions.items():
        body = re.search(r"^define [^\n]*@"+fn+r"\(.*?^}", ir, re.S | re.M)
        assert body and pattern in body[0], (fn, body and body[0])
        print(file, fn, pattern)

result = sp.check_output(["cargo","+1.96.0","run","--locked","--example","replacements"],text=True)
verify("inverse", result)
