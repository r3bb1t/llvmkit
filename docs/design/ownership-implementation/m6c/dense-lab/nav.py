import sys
sys.path.insert(0,"../performance-lab")
from navigate import *
def inspect():
    for unit,a,b in [('llvm_context','fn push_value(&self, data: ValueData) -> ValueSlot {','push_value'),('use_list','pub(crate) fn push_front(&mut self, edge: ValueUse)','push_front'),('value','pub(crate) struct ValueSlot(NonZeroUsize);','ValueSlot'),('use_list','pub(crate) struct UseList {','UseList')]:
        answer=query(IR+unit+'.rs',a,b,'refs')
        print(unit,b,len(answer),sorted({s['uri'].split('/')[-1] for s in answer})[:20])
editor.run(ROOT,inspect)
