import os,time,sys,json
from pathlib import Path
sys.path.insert(0,"../erasure")
import symbols as s
label=sys.argv[1]
if label=='tile':s.ROOT=Path(os.environ['N'])/'tile/index'
start=time.monotonic()
def collect():
    print(label,'quiescent_s',time.monotonic()-start,flush=True)
    for symbol,unit,needle,kind in [
        ('int_add','ir_builder','pub fn int_add<W, Lhs, Rhs, Name>','hover'),
        ('push_front','llvm_context','self.use_list_mut(value).push_front(edge);','defn'),
        ('add_use','llvm_context','pub(crate) fn add_use(&self, value: ValueSlot, edge: ValueUse)','refs')]:
        path=s.ROOT/(s.IR+unit+'.rs')
        text=path.read_text()
        assert text.count(needle)==1
        before=text[:text.index(needle)+needle.index(symbol)]
        args=dict(textDocument=dict(uri=path.as_uri()),position=dict(line=before.count('\n'),character=len(before.split('\n')[-1].encode('utf-16-le'))//2))
        if kind=='refs':args['context']=dict(includeDeclaration=False)
        elapsed=[]
        for _ in range(13):
            t=time.perf_counter_ns()
            reply=s.editor.call('textDocument/'+dict(defn='definition',hover='hover',refs='references')[kind],args)
            elapsed.append(round((time.perf_counter_ns()-t)/1e6,4))
            assert reply
        print(label,symbol,kind,len(reply),json.dumps(elapsed),flush=True)
s.editor.run(s.ROOT,collect)
