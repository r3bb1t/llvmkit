"""One checked occurrence base for two roles. Force specialization separately."""
from reuse import *
import measure
def sets(trial):return [(case(k,4096),36 if k=='high' else 16) for k in ('high','bounded','repeat','fold')]
def optimized(code,special):
    code=code.replace('let i = self.pool.plan()?;', 'let i=self.pool.plan()?;let lhs=i.checked_mul(2).ok_or(Storage)?;let rhs=lhs|1;')
    code=code.replace('i*2+1','rhs').replace('i*2','lhs')
    if special:
        code=code.replace('#[inline]\n    fn emit','#[inline(always)]\n    fn emit')
        assert '#[inline(always)]' in code
    assert 'let lhs=' in code
    return code
if 'build' in sys.argv:
    sys.path.insert(0,'.')
    from audit import paired
    opts=[k for i in flags['full'].split() for k in ('--cfg',i)]
    for name in ['proof','special']:
        special=name=='special'
        build(name+'-tests',optimized(reuse(True),special)+Path('reuse-test.rs').read_text(),ir=False,extra=opts+['--test','-Coverflow-checks=yes'])
        sp.run([W/(name+'-tests')],check=True)
        for profile in ['native','checked']:
            exe=name+'-'+profile
            build(exe,optimized(reuse(),special),profile,ir=False,extra=opts)
            sp.run(['size',W/exe],check=True)
            for s in ('high','repeat','bounded','mixed','fold','churn'):paired('slot-native',exe,s,256)
if 'time' in sys.argv:
    os.environ['SAMPLE_HOST']='evidence/placement.jsonl'
    measure.sets=sets
    for name in ('proof','special'):
        for p in ('checked','native'):
            measure.run('special',p,'slot-'+p,name+'-'+p)
        measure.run('overflow','checked',name+'-native',name+'-checked')
    measure.run('speed','native','llvm-native','special-native')
    measure.run('speed','core','llvm-core','special-native')
