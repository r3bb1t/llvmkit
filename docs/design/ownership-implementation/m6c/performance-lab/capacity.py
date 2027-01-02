"""Only diagnostic. Charge a known batch length to the timed publication region."""
from compile import *
from validate import check
from measure import run
if sys.argv[1]=='build':
    src=Path('compact.rs').read_text()
    start='let t1 = tick();'
    assert src.count(start)==1
    src=src.replace(start,start+'''
    let additional=n.checked_add(1).ok_or(Storage)?;
    graph.rows.data.try_reserve_exact(additional).map_err(|_|Storage)?;
    ''')
    build('planned-native',src,'native',ir=False)
    for exe in ['dense-native','pages-native','planned-native']:
        check('llvm-native',exe,'capacity')
else:
    os.environ['SAMPLE_HOST']='evidence/capacity-placement.jsonl'
    assert not Path(os.environ['SAMPLE_HOST']).exists()
    for exe in ['planned-native','pages-native']:
        run('capacity','native','dense-native',exe)
