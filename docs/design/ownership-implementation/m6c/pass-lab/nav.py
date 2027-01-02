import sys
sys.path.insert(0,"../performance-lab")
from navigate import *
def inspect():
    for unit,a,b in [('dominators',"fn compute_block_dominance<'graph",'compute_block_dominance'),('dominators','pub struct DominatorTree {','DominatorTree'),('pass_manager/analysis_manager',"fn function_key<'ctx, A, B>",'function_key'),('analysis/memory_ssa','pub struct MemorySsaAnalysis;','MemorySsaAnalysis')]:
        answer=query(IR+unit+'.rs',a,b,'refs')
        print(unit,b,len(answer),sorted({s['uri'].split('/')[-1] for s in answer})[:30])
editor.run(ROOT,inspect)
