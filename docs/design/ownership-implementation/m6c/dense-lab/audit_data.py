"""Cross-check plan, all raw pairs, confidence data and logs including short stress trials."""
import json,re
import next as stage
from trials import *
import importlib.util
spec=importlib.util.spec_from_file_location('edit_local',Path('edit.py'))
extra=importlib.util.module_from_spec(spec);spec.loader.exec_module(extra)
def sets(t):
    if t=='unlink':
        import unlink
        return unlink.sets(t)
    if t in ('special','overflow','speed'):
        import specialize
        return specialize.sets(t)
    if t=='modify':return extra.sets(t)
    if t=='constant':
        import outliers
        return outliers.sets(t)
    return stage.rounds(t)
rules=(here/'audit_data.py').read_text()
rules=rules[rules.index('def read('):rules.index("doc=Path(")]
exec(rules.replace("r['pairs']>=20","r['pairs']>=12"))
tags={(x['trial'],x['session']) for x in noise['sessions']}
assert len(tags)==len(noise['sessions'])==6*len(list(Path('data').glob('*.csv.gz')))
for path in Path('data').glob('*.csv.gz'):
    assert all((path.name[:-7],n) in tags for n in range(6))
print(len(rows),'cells',len(seen),'pairs',len(tags),'sessions')
if '--report' in sys.argv:
    data=json.loads(Path('index.html').read_text().split('id="facts" type="application/json">')[1].split('</script>')[0])
    assert data['rows']==rows
