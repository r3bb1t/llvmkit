"""No exclusion rule. Session-level steal and within-case order/CPU sensitivity."""
from measure import *
from collections import defaultdict
import statistics as st,json,math
def mid(xs):return round(st.median(xs),4)
def stats(x):return dict(zip(*[iter(x.split())]*2))
def reduce_log(path):
    log=[json.loads(line) for line in open(path)]
    assert len(log)%2==0
    out=[]
    for a,b in zip(log[::2],log[1::2]):
        assert a[:3]==b[:3] and a[3]=='start' and b[3]=='end'
        delta=[int(y)-int(x) for x,y in zip(a[-1].split()[1:9],b[-1].split()[1:9])]
        steal=round(delta[7]/sum(delta),5) if len(delta)>=8 and sum(delta) else None
        throttle=int(stats(b[5])['throttled_usec'])-int(stats(a[5])['throttled_usec'])
        out.append(dict(trial=a[0],session=a[1],cpu=a[2],elapsed=round(b[4]-a[4],2),steal=steal,throttled_us=throttle))
    return out
def order(path):
    buckets=defaultdict(list)
    with gzip.open(path,'rt') as f:
        rows=csv.DictReader(f)
        for r in rows:
            q=next(rows)
            a,b=(r,q) if r['side']=='0' else (q,r)
            assert all(a[k]==b[k] for k in ('case','n','session','order','cpu','pair'))
            times=[int(v['emit_wall']) for v in (a,b)]
            cpus=[int(v['emit_cpu']) for v in (a,b)]
            buckets[a['case'],int(a['n'])*int(a['groups'])].append([int(a['cpu']),int(a['order']),times[1]/times[0],cpus[1]/cpus[0],*(w/c for w,c in zip(times,cpus))])
    for (s,n),vals in buckets.items():
        def split(j,x):
            rows=[v for v in vals if v[j]==x]
            return [mid(v[2] for v in rows),mid(v[3] for v in rows)]
        # Equal weight to both orders within each complete AB/BA cycle.
        # Only the allocator screen has odd session length. Keep all its
        # individual observations in the bins and leave this field absent.
        cycle=None
        if len(vals)%12==0:
            pairs=list(zip(vals[::2],vals[1::2]))
            assert all(a[0]==b[0] and a[1]!=b[1] for a,b in pairs)
            cycle=[mid(math.sqrt(a[j]*b[j]) for a,b in pairs) for j in (2,3)]
        yield dict(cycle=cycle,file=path.name,case=s,n=n,cpu1=split(0,1),cpu3=split(0,3),ab=split(1,0),ba=split(1,1),
                   large_gap=[sum(v[j]>1.10 for v in vals) for j in (4,5)],pairs=len(vals))
if __name__=='__main__':
    out=reduce_log('evidence/placement.jsonl')
    if Path('evidence/stress-placement.jsonl').exists():out.extend(reduce_log('evidence/stress-placement.jsonl'))
    if Path('evidence/checked-placement.jsonl').exists():out.extend(reduce_log('evidence/checked-placement.jsonl'))
    if Path('evidence/capacity-placement.jsonl').exists():out.extend(reduce_log('evidence/capacity-placement.jsonl'))
    rows=[r for p in sorted(Path('data').glob('*.csv.gz')) for r in order(p)]
    print(json.dumps(dict(sessions=out,cases=rows),separators=(',',':')))
