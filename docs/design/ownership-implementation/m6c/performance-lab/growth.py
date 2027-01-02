"""Aggregate independent allocator snapshots. Preserve all points including growth."""
import json,gzip,statistics as st
from collections import defaultdict
def median(xs):return round(st.median(xs),2)
memory=defaultdict(list)
from pathlib import Path
for exe,s,n,phases,lines in (json.loads(l) for f in sorted(Path('evidence').glob('*memory.jsonl')) for l in f.open()):
    pre,live,verified,dropped=phases
    row=[(p[k]-pre[k])*1024/n for p,k in [(live,0),(live,1),(verified,1),(dropped,1),(dropped,2)]]
    if lines:
        end,dt,a,d,r,b,o,net=map(int,lines[0].split())
        row.extend([v/n for v in (a,d,r,b,o,b-o)])
    memory[exe,s,n].append(row)
out={'memory':[[*key,*(round(st.median(v),7) for v in zip(*values))] for key,values in memory.items()]}
ticks=defaultdict(list)
bins=defaultdict(list)
for line in gzip.open('data/marginal.txt.gz','rt'):
    rep,s,chunk,exe,*rest=line.split()
    end,dt,a,d,r,b,o,net=map(int,rest)
    size=int(chunk)
    if end==size:last=[0]*6
    diff=[x-y for x,y in zip((a,d,r,b,o,net),last)]
    last=[a,d,r,b,o,net]
    ticks[exe,s,size,end].append([dt/size,*diff])
    if size==128:
        # Distinguish all large allocation bursts, whichever table triggered them.
        bins[exe,s,(end-1)//8192,bool(diff[3]>200000)].append(dt/size)
out['points']=[[*k,*map(median,zip(*vals))] for k,vals in ticks.items() if k[2]==1 or k[3]<=8192 or median(x[4] for x in vals)>200000]
out['bins']=[[*k,len(v),median(v)] for k,v in bins.items()]
print(json.dumps(out,separators=(',',':')))
