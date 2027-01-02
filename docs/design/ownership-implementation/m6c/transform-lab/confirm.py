"""Fresh rebuild after the shared role projection. Directly pair alternatives again."""
from audit import *
from trials import run,more,measure
def worker(k):
    return 'tx-final-'+k+'-splice-reverse'
binary_cases=('chain','fan','cold','calls','join')
def check():
    for k in kinds:
        for n in (16,257):
            w='matched-core'; f,h,_=emit(w,'run_'+k,n,3)
            z=verify(f)
            for w in (worker('flat'),worker('fixed')):
                for mode in (('run','binary') if k in binary_cases else ('run',)):
                    f,a,_=emit(w,mode+'_'+k,n,3)
                    assert a==h and verify(f)==z
            print(k,n,*h,z[1],flush=True)
def timeall():
    cases=[]
    more(' '.join('run_'+k for k in kinds),[2048],1,14,to=cases)
    more('run_fan run_chain run_cold run_flow',[16384],1,4,to=cases)
    more('run_fan run_chain run_cold run_flow',[65536],1,2,to=cases)
    more('run_mixed run_chain run_cold run_flow',[2048],8,8,to=cases)
    for k in ('flat','fixed'):
        measure('final'+k,'matched-core',worker(k),cases)
    measure('direct',worker('fixed'),worker('flat'),cases)
    class Direct(run.Worker):
        def call(self,key,n,r):
            if self.name!='binary-right':key='run_'+key.split('_',1)[1]
            return super().call(key,n,r)
    run.Worker=Direct
    if not (X/'binary-right').exists():(X/'binary-right').symlink_to(X/worker('fixed'))
    ab=[]
    more(' '.join('binary_'+k for k in binary_cases),[256,2048],1,16,to=ab)
    measure('patterns',worker('fixed'),'binary-right',ab)
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
