"""Aggregate independent diagnostics, never the paired timer."""
import json,statistics as st
from collections import defaultdict
from pathlib import Path
def records(*names):
    for name in names:
        for l in Path('evidence/'+name+'.jsonl').read_text().splitlines():
            if l.startswith('['):yield json.loads(l)
costs=[]
samples=defaultdict(list)
for exe,s,n,p,lines in records('alloc','more'):
    if not exe.startswith('alloc-') and not exe.startswith('pulse'):continue
    nums=[int(y) for y in lines[0].split()] if lines else [0]*8
    samples[exe,n].append([(p[j][k]-p[0][k])*1024/n for j,k in [(1,0),(1,1),(2,1),(3,1),(3,2)]]+
        ([*nums[2:5],(nums[5]-nums[6])/n] if lines else [0]*4))
for (exe,n),a in samples.items():
    assert len(a)==3
    costs.append(dict(name=exe,n=n,**dict(zip('rss live verified retained peak alloc free realloc net'.split(),[round(st.median(b),3) for b in zip(*a)]))))
profiles=[]
for name,case,n,e,data in records('counters','more'):
    if not name.endswith('val') and name!='probe-release':continue
    profiles.append(dict(name=name,case=case,n=n,**dict(zip(e,[round(i/n,3) for i in data['emit']]))))
json.dump(dict(memory=costs,counters=profiles),open('evidence/costs.json','w'),separators=(',',':'))
for t in profiles:
    if t['case']=='high':print(t['name'],*[t[k] for k in ('Ir','Dr','Dw','Bc','Bcm','Bi','D1mr','D1mw')])
for t in costs:
    if t['n']==100000:print(t['name'],t['live'],t['peak'],t['alloc'],t['net'])
