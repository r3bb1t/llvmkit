"""Second round. Timing schedule for physical and downstream alternatives."""
from trials import run,more,measure,X,sys
class Paired(run.Worker):
    def call(self,key,n,r):
        if self.name=='tx-page' and key.split('_')[0] in ('role','dynamic','work','split','audit'):
            key='run_'+key.split('_',1)[1]
        return super().call(key,n,r)
def cases():
    cand={}
    allcases='run_many run_fan run_mixed run_chain run_join run_calls run_cold run_flow'
    ab=[]
    more('run_fan run_chain run_cold run_many run_flow run_mixed',[256,2048],1,10,to=ab)
    for k in ('fixed','splice','reverse','fixed-splice-reverse','flat-splice-reverse'):
        cand['unit'+k]=('tx-page','tx-'+k,ab)
    main=[]
    more(allcases,[32],1,34,to=main)
    more(allcases,[256,2048],1,12,to=main)
    more('run_chain run_fan run_cold run_flow',[16384],1,6,to=main)
    more('run_chain run_mixed run_flow run_cold',[2048],8,8,to=main)
    for k in ('flat','fixed'):
        cand['end'+k]=('matched-core','tx-'+k+'-splice-reverse',main)
    api=[]
    for mode in ('role','dynamic','work','split','audit'):
        more(' '.join(mode+'_'+s for s in ('chain','fan','calls','join')),[256,2048],1,12,to=api)
    more('audit_chain work_chain audit_join',[2048],8,6,to=api)
    cand['api']=('tx-page','api-right',api)
    return cand
if __name__=='__main__':
    run.Worker=Paired
    if not (X/'api-right').exists():(X/'api-right').symlink_to(X/'tx-page')
    tests=cases()
    for name in sys.argv[1:] or tests:measure(name,*tests[name])
