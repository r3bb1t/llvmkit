from make import *
import measure as m
os.environ['LK_ABLATION']='55'
case=m.case
def sets(t):
    if t=='step':return [(case('high',4096),36),(case('bounded',4096),8),(case('repeat',4096),8)]
    if t in ['match','vsindex','anchor','nativecore','build','check']:
        return [(case(k,n),36 if n==4096 and k=='high' else 8) for n in ([256,4096] if t in ('match','anchor','nativecore') else [4096]) for k in ('high','bounded','repeat','fold','literal')]
    if t=='growth':
        return [(case('high',n),4) for n in [65533,65536,100000,131069,131072,262141,262144]]
    if t=='deep':return [(case('high',1000000),2)]
    if t=='features':return [(case(k,4096),12) for k in ('mixed','bind','notes','callback','narrow','churn')]
    if t=='many':return [(k,8) for k in [case('continuous',4096,s='high'),case('reopen',4096,c=1,s='high'),case('interleave',256,16,1,'high'),case('serial',256,16,256,'high'),case('frequency',4096,c=32,s='high')]]
    if t=='crate':return [(case(k,4096),8) for k in ('dynamic','protected','named','independent')]+[(case('high',n),4) for n in (32768,100000)]
    if t=='frontend':return [(case(k,n),6) for k,n in [('cfg',64),('fp',512),('switch',512),('memory',512),('gep',512),('call',512),('cast',512),('cmp',512),('edit',512),('aggregate',512)]]
    if t=='scan':return [(case(k,4096),16) for k in ('inst','operands','reverse')]
    if t=='direct':return [(case('operands',4096),18),(case('operands',32768),4)]
    if t=='lifter':return [(case('step',1),100),(case('linear',100),20),(case('linear',1000),8),(case('linear',10000),4),(case('alternate',1000),8)]
    if t=='largeapp':return [(case('linear',100000),2)]
    raise ValueError(t)
m.sets=sets
runs=[]
def add(trial,a,b,p='native'):
    runs.append((trial,p,a,b))
def plan(group):
    if group=='stages':
        for a,b in [('dense','slim'),('slim','word'),('slim','loc'),('loc','order'),('order','math'),('math','full'),('full','block'),('full','cache'),('full','large'),('full','direct')]:add('step',a+'-native',b+'-native')
        for s in ['dense','slim','full','block','direct']:add('match','llvm-native',s+'-native')
        add('match','llvm-release','full-release','release')
        add('nativecore','llvm-core','full-native','core')
        add('check','full-native','full-checked','overflow')
        add('many','llvm-native','full-native')
        add('features','full-native','block-native')
    if group=='size':
        for b in ['full','cache','block']:add('growth','dense-native',b+'-native')
        add('deep','llvm-native','block-native')
    if group=='crate':
        for p in ['native','release']:
            for key in ['range','tile']:
                add('vsindex','ix55-'+p,key+'-'+p,p)
            for key in ['rust','ix55','tile']:add('anchor','llvm-'+p,key+'-'+p,p)
            add('frontend','wide-'+p,'twide-'+p,p)
        add('nativecore','llvm-core','tile-native','core')
        add('crate','llvm-native','tile-native')
        add('many','llvm-native','tile-native')
    if group=='apps':
        for b in ['iwlift','prevsteps','tilesteps']:
            if b=='iwlift':continue
            add('lifter','basesteps',b,'release')
        add('largeapp','basesteps','tilesteps','release')
        add('scan','traverse-release','tscan','release')
        add('direct','scan','fixed','release')
        add('direct','tscan','tfixed','release')
    if group=='build':
        for key in ['thin','pgo','outline']:add('build','full-native',key+'-native')
    if not runs:raise ValueError(group)
if __name__=='__main__':
    os.environ['SAMPLE_HOST']='evidence/placement.jsonl'
    for group in sys.argv[1:]:
        runs.clear();plan(group)
        for t,p,a,b in runs:
            path=Path(f'data/{t}-{p}-{b}-system.csv.gz')
            if path.exists():
                with m.gzip.open(path,'rt') as f:assert sum(1 for _ in f)==1+12*sum(k for _,k in sets(t))
            else:m.run(t,p,a,b)
