"""Final variant and decomposition. Keep unlike single passes out of timing pairs."""
from audit import canonical,emit,verify,kinds,execute
from trials import *
from collections import Counter
import subprocess as sp
def check():
    for k in kinds:
        for n in (33,257):
            w='matched-core'; f,h,_=emit(w,'run_'+k,n,3)
            z=verify(f)
            for w in ('key-fixed-splice-reverse','key-flat-splice-reverse','diagkey'):
                f,a,_=emit('tx-'+w,'run_'+k,n,3)
                assert a==h and verify(f)==z
            print('key',k,n,*h,z[1],flush=True)
    for k in ('simp','dce','dompipe','static','pipe'):
        for n in (16,64,512):
            src=P/f'inputs/many{n}.ll'
            target=execute(src)
            results=[]
            for w in ('narrow','ref-core'):
                f,h,trace=emit(w,k+'_many',n)
                v,e=verify(f)
                assert e==target
                print(k,n,w,h,e,dict(Counter(trace.splitlines())),flush=True)
                results.append(v)
            assert (results[0]==results[1])==(k!='simp')
def measure_all():
    ab=[]
    more('run_fan run_chain run_cold run_many run_flow run_mixed run_join run_calls',[256,2048],1,12,to=ab)
    more('run_chain run_fan run_cold run_flow',[16384],1,6,to=ab)
    for k in ('fixed','flat'):
        a=k+'-splice-reverse'
        measure('const'+k,'tx-'+a,'tx-key-'+a,ab)
        measure('last'+k,'matched-core','tx-key-'+a,ab)
    sub=[]
    more('dce_many dompipe_many static_many pipe_many',[16,64,512],1,8,to=sub)
    measure('parts','ref-core','narrow',sub)
    class Typed(run.Worker):
        def call(self,key,n,r):
            if self.name=='right-static':key='static_many'
            return super().call(key,n,r)
    if not (X/'right-static').exists():(X/'right-static').symlink_to(P/'narrow')
    run.Worker=Typed
    measure('generic','narrow','right-static',[c for c in sub if c[0]=='pipe_many'])
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
