"""One network-free HTML artifact from the audited clock summaries."""
from pathlib import Path
import json
rows=json.loads(Path('evidence/summary.json').read_text())
steal=sorted(x for v in json.loads(Path('evidence/steal.json').read_text()).values() for x in v if x is not None)
import statistics
text=Path('review.template').read_text()
assert len(set((v['trial'],v['key'],v['n'],v['r'])for v in rows))==len(rows)
for k,v in dict(DATA=json.dumps(sorted(rows,key=lambda v:(v['trial'],v['key'],v['n'],v['r'])),separators=(',',':')),PAIRS=f"{sum(v['pairs'] for v in rows):,}",STEAL=f"{statistics.median(steal):.1f}",SESSIONS=len(steal)).items():
    text=text.replace('@@'+k+'@@',str(v))
Path('index.html').write_text(text)
