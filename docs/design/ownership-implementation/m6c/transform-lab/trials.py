"""Paired worker schedule. The pass-lab runner provides clocks, balancing and host accounting."""
import sys,os
from pathlib import Path
sys.path.insert(0,'../pass-lab')
import run
from run import more,measure
X=Path(os.environ['X'])
P=run.P
run.P=X
def plan():
    groups={}
    old=[]
    more('pipe_many',[16,64],1,16,to=old)
    more('pipe_many',[128,512,1024],1,6,to=old)
    groups['stock']=('ref-core','kit-native',old[:3])
    groups['operation']=('kit-native','narrow',old[:3])
    groups['legacy']=('kit-native','tx-xonly',old[:3])
    groups['gap']=('ref-core','narrow',old)
    groups['replay']=('ref-core','tx-xonly',old)
    groups['store']=('narrow','tx-xonly',old)
    main=[]
    allcases='run_many run_fan run_mixed run_chain run_join run_calls run_cold run_flow'
    more(allcases,[16],1,34,to=main)
    more(allcases,[256],1,16,to=main)
    more('run_many run_fan run_chain run_cold run_flow run_mixed run_calls run_join',[2048],1,8,to=main)
    more('run_chain run_fan run_flow run_cold',[16384],1,4,to=main)
    more('run_mixed run_cold run_many run_chain run_flow',[256,2048],8,10,to=main)
    groups['match']=('matched-core','tx-page',main)
    groups['standard']=('matched-release','tx-release',[c for c in main if c[1]==256 and c[2]==1])
    variants=[]
    more('run_many run_fan run_mixed run_chain run_flow run_cold',[256,4096],1,8,to=variants)
    more('run_mixed run_chain run_cold',[2048],8,6,to=variants)
    for k in ('flat','linked','wide','tiny','checked'):
        groups['test'+k]=('tx-page','tx-'+k,variants)
    small=[]
    more('run_flow',[64,512,2048],1,8,to=small)
    more('batch_chain',[64,512,4096],8,10,to=small)
    groups['expire']=('tx-page','tx-invalidate',small)
    stress=[]
    more('run_chain run_fan run_cold run_flow',[65536],1,2,to=stress)
    groups['largest']=('matched-core','tx-page',stress)
    return groups
if __name__=='__main__':
    groups=plan()
    for trial in sys.argv[1:] or groups:
        a,b,c=groups[trial]
        for name in (a,b):
            if not (X/name).exists():(X/name).symlink_to(P/name)
        measure(trial,a,b,c)
