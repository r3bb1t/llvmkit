"""Compare all lab direct requests with LLVM 22.1.4 IRBuilder's fold routes."""
from pathlib import Path
import re
import sys
import tempfile
from variants import prepare, compile_at, modes

source = Path(sys.argv[1])
header = (source/"include/llvm/IR/IRBuilder.h").read_text()
cpp = (source/"lib/IR/IRBuilder.cpp").read_text()
route = {"BinOp":"Plain","NoWrapBinOp":"NoWrap","ExactBinOp":"Exact","BinOpFMF":"FastMath"}
entries = re.findall(r"Folder\.Fold(\w+)\(\s*Instruction::(\w+),",header)
calls = {op:route[hook] for hook,op in entries if hook in route}
assert len(calls)==18 and "Folder.FoldCmp(P, LHS, RHS)" in header and "Folder.FoldCmp(P, LHS, RHS)" in cpp
calls.update(ICmp="Cmp",FCmp="Cmp")
# Independent public spelling contract, deliberately not read from the tested catalog.
names = dict(Add="int_add", Sub="int_sub", Mul="int_mul", FAdd="fp_add", FSub="fp_sub",
             FMul="fp_mul", FRem="fp_rem", FDiv="fp_div", ICmp="int_eq", FCmp="fp_oeq")
probes = ["use catalog::*; fn main() { scope(|b| {"]
for op,hook in calls.items():
    family,ty = ("Float","F32") if op.startswith("F") else ("Integer","I32")
    answer = "I1" if op in ("ICmp","FCmp") else ty
    method = names.get(op,op.lower())
    probes.append(f"""
        let x = b.parameter::<{ty.lower()}>();
        let y = b.parameter::<{ty.lower()}>();
        let result: Operand<'_,{answer.lower() if answer!='I1' else 'bool'}> = b.{method}(x,y);
        assert_eq!(b.last_hook(),Some(Hook::{hook}));
        let row = b.observe(result).unwrap();
        assert_eq!((row.opcode,row.family,row.result), (Opcode::{op},Family::{family},Type::{answer}));
        assert_eq!((b.occurrences(x),b.occurrences(y)),(1,1));""")
probes.append("assert!(b.independent_check() && b.shared_check()); }); }")
for mode in modes:
    with tempfile.TemporaryDirectory() as base:
        path = Path(base)/mode
        prepare(path,mode)
        (path/"examples/routes.rs").write_text("\n".join(probes))
        compile_at(path,["run","--locked","--example","routes"])
        print(mode,len(calls),"ordinary requests, projections, hooks and occurrence pairs passed")
