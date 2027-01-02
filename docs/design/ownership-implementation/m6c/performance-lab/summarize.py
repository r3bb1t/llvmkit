"""Paired effects. Resample sessions and consecutive complete AB/BA cycles."""
import numpy as np
from measure import *
from collections import defaultdict
import hashlib,json

def distributions(v):
    return [round(float(x),3) for x in np.percentile(v,[5,50,95,99])]
def summarize(path):
    buckets=defaultdict(list)
    with gzip.open(path,'rt') as f:
        for r in csv.DictReader(f):
            buckets[r['case'],int(r['n']),int(r['groups']),int(r['chunk'])].append(r)
    for (name,n,g,c),rs in sorted(buckets.items()):
        r=rs[0]
        info={x:r[x] for x in ['profile','trial','shape','allocator']}
        rs.sort(key=lambda t:(int(t['session']),int(t['pair']),int(t['side'])))
        sessions=len(set(t['session'] for t in rs))
        m=len(rs)//(2*sessions)
        assert len(rs)==m*sessions*2
        for i in range(0,len(rs),2):
            a,b=rs[i:i+2]
            assert a['side']=='0' and b['side']=='1' and a['order']==b['order']
            assert a['pair']==b['pair']==str(i//2%m) and a['count']==b['count'] and a['uses']==b['uses']
        vals=np.asarray([[int(t[s+'_'+q]) for s in PHASES for q in ['wall','cpu']] for t in rs],dtype=float).reshape(sessions,m,2,7,2)/(n*g)
        assert np.all(vals>=0)
        rng=np.random.default_rng(int(hashlib.sha256((path.name+name+str(n)).encode()).hexdigest()[:10],16))
        reps=2000
        S=rng.integers(sessions,size=(reps,sessions,1))
        block=min(5,max(1,int(np.sqrt(m//2))))
        seq=rng.integers(m//2,size=(reps,sessions,(m//2+block-1)//block,1))
        cycles=((seq+np.arange(block))%(m//2)).reshape(reps,sessions,-1)[:,:,:m//2]
        ids=(2*cycles[:,:,:,None]+np.arange(2)).reshape(reps,sessions,-1)
        if m%2: # legacy 25-pair allocator row, include the unpaired final order
            seq=rng.integers(m,size=(reps,sessions,(m+2*block-1)//(2*block),1))
            ids=((seq+np.arange(2*block))%m).reshape(reps,sessions,-1)[:,:,:m]
        info.update(case=name,n=n,g=g,chunk=c,base=rs[0]['impl'],impl=rs[1]['impl'],pairs=m*sessions,block=block*2)
        for tag,arr in [('wall',vals[:,:,:,1,0]),('cpu',vals[:,:,:,1,1]),('total',vals[:,:,:,:,0].sum(axis=3)),('totalcpu',vals[:,:,:,:,1].sum(axis=3))]:
            assert np.all(arr>0)
            ratio=arr[:,:,1]/arr[:,:,0]
            samples=np.median(ratio[S,ids],axis=(1,2))
            info[tag]=dict(a=distributions(arr[:,:,0]),b=distributions(arr[:,:,1]),ratio=distributions(ratio),
                ci=[round(x,4) for x in np.percentile(samples,[2.5,97.5])],upper=round(float(np.percentile(samples,95)),4),
                sessions=[round(float(x),3) for x in np.median(ratio,axis=1)])
        info['phases']=np.median(vals[:,:,:,:,0],axis=(0,1)).round(3).tolist()
        yield info
if __name__=='__main__':
    files=sorted(Path('data').glob('*.csv.gz')) if len(sys.argv)==1 else map(Path,sys.argv[1:])
    out=[r for p in files for r in summarize(p)]
    Path('evidence/summary.json').write_text(json.dumps(out,separators=(',',':'))+'\n')
    print(len(out),'rows',sum(x['pairs'] for x in out),'pairs')
    for r in out:
        if r['case']=='high' and r['n'] in (256,4096,100000):
            w=r['wall']
            print(r['profile'],r['impl'],r['allocator'],r['n'],w['a'][1],w['b'][1],w['ratio'][1],w['ci'])
