"""Check observed files against the declared cases, counts and delivery summary."""
from measure import *
import json,re
def read(name):return json.loads(Path('evidence/'+name+'.json').read_text())
rows=read('summary')
noise=read('noise')
readout={}
for r in rows:
    file='-'.join(r[key] for key in ('trial','profile','impl','allocator'))+'.csv.gz'
    cell=file,r['case'],r['n']*r['g']
    assert cell not in readout
    assert r['pairs']>=20 and len(r['wall']['sessions'])==6
    readout[cell]=r
assert set(readout)=={(r['file'],r['case'],r['n']) for r in noise['cases']}
seen=set()
for path in sorted(Path('data').glob('*.csv.gz')):
    with gzip.open(path,'rt') as f:
        reader=csv.DictReader(f)
        for r in reader:
            q=next(reader)
            a,b=(r,q) if r['side']=='0' else (q,r)
            assert all(a[t]==b[t] for t in COLS[:7]+COLS[9:16])
            assert (r['side'],q['side'])==((r['order'],str(1-int(r['order']))))
            session=int(r['session'])
            assert int(r['cpu'])==[1,3][session%2]
            key=path.name,r['case'],int(r['n'])*int(r['groups'])
            row=readout[key]
            assert (a['impl'],b['impl'])==(row['base'],row['impl'])
            id=key,session,int(r['pair'])
            assert id not in seen
            seen.add(id)
            assert int(r['bytes'])>0 and int(q['bytes'])>0
        for (c,s,n,g,h),samples in sets(r['trial']):
            item=readout[path.name,c,n*g]
            assert item['pairs']==samples*6 and item['shape']==s
            assert all(((path.name,c,n*g),i,k) in seen for i in range(6) for k in range(samples))
assert len(seen)==sum(r['pairs'] for r in rows)
doc=Path('index.html').read_text()
facts=json.loads(re.search('<script id="facts" type="application/json">(.*?)</script>',doc).group(1))
assert facts['rows']==rows and facts['growth']==read('growth') and facts['noise']==noise['cases']
print(len(rows),'configurations',len(seen),'pairs with matching counts, uses, cases, positions and clocks in raw files and estimates')
print(len(noise['sessions']),'session controls, all expected sessions and both paired orders accounted for in the acquisition data')
print('Embedded estimates, memory series and order diagnostics match source data')
