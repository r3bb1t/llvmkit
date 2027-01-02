"""Audit raw AB/BA cycles, hierarchical median intervals, clock and order effects."""
from run import *
import numpy as np
from collections import defaultdict
def med(x,axis=None):return np.round(np.median(x,axis=axis),4).tolist()
def dist(x):return np.round(np.percentile(x,[5,50,95,99]),4).tolist()
def compile_file(path):
 name=path.stem
 hosts=list(map(json.loads,path.with_suffix('.host').read_text().splitlines()))
 assert len(hosts)==6
 steals=[]
 for i,(s,cpu,left,right,a,b) in enumerate(hosts):
    assert i==s and cpu==1+2*(s%2)
    d=np.array(b[1])-a[1]
    steals.append(None if not d.sum() else round(100*d[7]/d.sum(),2))
 cases=defaultdict(list)
 with gzip.open(path,'rt')as f:
    for line in f:
        s,cpu,key,n,r,i,ab,a,b=json.loads(line)
        fields=1 if left=="change" else 2
        assert a[:fields]==b[:fields] and len(a)==len(b)==17 and cpu==hosts[s][1]
        cases[key,n,r].append((s,i,ab,a,b))
 if name in plan():
    l,h,expected=plan()[name]
    assert (l,h)==(left,right)
    assert {(k,n,r,len(v)) for (k,n,r),v in cases.items()}=={(k,n,r,count*6) for k,n,r,count in expected}
 for (key,n,r),values in cases.items():
    pairs=len(values);assert pairs%12==0
    repeats=pairs//6
    for j,(s,i,o,a,b) in enumerate(values):
        assert (s,i)==divmod(j,repeats)
        if i%2:assert o!=values[j-1][2]
    orders=np.array([v[2] for v in values])
    arr=np.array([[v[3][3:],v[4][3:]] for v in values],float).reshape(pairs,2,7,2)
    assert np.all(arr>=0)
    rng=np.random.default_rng(746511)
    # First draw independent processes, then complete opposite-order cycles.
    sessions=rng.integers(6,size=(2000,6,1,1))
    blocks=repeats//2
    span=2 if blocks>=6 and blocks%2==0 else 1
    cycles=rng.integers(blocks//span,size=(2000,6,blocks//span,1))
    idx=(sessions*repeats+cycles*2*span+np.arange(2*span)).reshape(2000,pairs)
    rec=dict(trial=name,key=key,n=n,r=r,left=left,right=right,pairs=pairs,steps=span*2,phases=med(arr,0),outputs=values[0][3][:2])
    for m,x in [('wall',arr[:,:,3,0]),('cpu',arr[:,:,3,1]),('life',arr[:,:,:,0].sum(2)),('lifeCPU',arr[:,:,:,1].sum(2))]:
        assert np.all(x>0),(name,key,n,m,x.min())
        ratios=x[:,1]/x[:,0]
        samples=np.median(ratios[idx],axis=1)
        rec[m]=dict(a=dist(x[:,0]),b=dist(x[:,1]),ratio=dist(ratios),ci=np.round(np.percentile(samples,[2.5,97.5]),4).tolist(),sessions=med(ratios.reshape(6,repeats),1),order=[med(ratios[orders==o]) for o in (0,1)],cpu=[med(ratios.reshape(6,repeats)[o::2]) for o in (0,1)])
    yield rec,steals
if __name__=='__main__':
 rows=[];noise={}
 for path in sorted(Path('data').glob('*.gz')):
    for rec,h in compile_file(path):
        rows.append(rec);noise[path.stem]=h
        if path.stem in sys.argv:
            m=rec['wall']
            print(rec['key'],rec['n'],*[round(m[f][1]/rec['r'],1) for f in ('a','b')],m['ratio'][1],m['ci'],rec['life']['ratio'][1])
 for k,v in [('summary',rows),('steal',noise)]:
    Path('evidence/'+k+'.json').write_text(json.dumps(v,separators=(',',':'))+'\n')
 print('cells',len(rows),'pairs',sum(v['pairs'] for v in rows),'sessions',len(noise)*6,'steal',dist([v for h in noise.values()for v in h if v is not None]))
