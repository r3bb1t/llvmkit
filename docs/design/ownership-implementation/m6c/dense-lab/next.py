from trials import *
def rounds(t):
    if t=='loop':return [(case('loop',n),k) for n,k in [(100,20),(1000,10),(10000,4)]]
    if t=='cache':return [(case(s,4096),10) for s in ('cached','invalidate','preserve')]
    if t=='diff':return [(case(s,4096),12 if s!='high' else 36) for s in ('high','bounded','repeat','fold','literal','churn')]
    if t=='confirm':return [(case('high',4096),60),(case('bounded',4096),16),(case('repeat',4096),12)]
    if t=='edges':return [(case('high',n),2) for n in (100000,262141,262144)]
    if t=='regression':return [(case('step',1),120)]
    if t=='entity':return [(case('high',4096),32),(case('bounded',4096),12)]
    return sets(t)
m.sets=rounds
if __name__=='__main__':
    os.environ['SAMPLE_HOST']='evidence/placement.jsonl'
    add('direct','tscan','borrow','release')
    add('loop','baseloops','tileloops','release')
    add('cache','baseanalysis','tileanalysis','release')
    add('regression','lift','iwlift','release')
    add('entity','dense-native','entity-native')
    for b in ('fuse','prefix','tight','leaf','slot','chunk'):add('diff','full-native',b+'-native')
    for b in ('tight','slot','chunk'):add('match','llvm-native',b+'-native')
    add('confirm','llvm-native','slot-native')
    add('confirm','llvm-core','slot-native','core')
    add('match','llvm-release','slot-release','release')
    add('check','slot-native','slot-checked','overflow')
    add('features','full-native','slot-native')
    add('many','llvm-native','slot-native')
    add('edges','llvm-native','chunk-native')
    add('deep','llvm-native','chunk-native')
    for t,p,a,b in runs:
        if not Path(f'data/{t}-{p}-{b}-system.csv.gz').exists():m.run(t,p,a,b)
