"""Separated instrumented builds. The previous lab supplies the pinned tools."""
from consumers import *
import re
def build_probes(extra=False):
    alloc=['--extern','stats_alloc='+str(W/'libstats_alloc.rlib')]
    pulse=(W/'pulse55.rs').read_text()
    for b in ([] if extra else ['tile','range']):
        build('alloc-'+b,pulse,fork=b,extra=alloc)
    standard=compiler.dep
    def libc(name,mode='release',fork=False):
        if name!='rustix':return standard(name,mode,fork)
        return next(f for f in (W/'cargo/release/deps').glob('librustix-*.rlib') if 'use-libc' in json.load(open(f.parent.parent/'.fingerprint'/f.stem[3:]/'lib-rustix.json'))['features'])
    from reuse import reuse
    for k in (['slot','chunk'] if extra else ['slim','full','block','cache','direct','large']):
        src=reuse() if extra else source()
        cfg=[arg for f in flags[{'slot':'full','chunk':'cache'}.get(k,k)].split() for arg in ('--cfg',f)]
        instrument=src.replace('let t1 = tick();','let region=stats_alloc::Region::new(GLOBAL);stop();let t1=tick();').replace('let t2 = tick();','let x=region.change();stop();let t2=tick();').replace('let t5 = tick();','stop();let t5=tick();').replace('let t7 = tick();','''stop();println!("{} 0 {} {} {} {} {} {}",n,x.allocations,x.deallocations,x.reallocations,x.bytes_allocated,x.bytes_deallocated,x.bytes_reallocated);let t7=tick();''')
        instrument+='\n#[global_allocator]'+pulse.split('#[global_allocator]')[1]
        build('alloc-'+k,instrument,ir=False,extra=cfg+alloc)
        if k not in ('cache','large'):
            compiler.dep=libc
            build(k+'-val',src,ir=False,extra=cfg)
            compiler.dep=standard
    if extra:return
    for name,file in [('fixed',(W/'fixed.rs')),('scan',(W/'scan.rs'))]:
        compiler.dep=libc
        build(name+'-val',file.read_text())
        compiler.dep=standard
def memory(extra=False):
    code=(here/'pulse.py').read_text().split('def collect():')[0].replace("exe=='pulse55'","exe!='pulse0'")
    scope={};exec(code,scope)
    for k in range(3):
        for name in (['alloc-slot','alloc-chunk'] if extra else ['pulse-release','pulse0','pulse55','alloc-range','alloc-tile','alloc-slim','alloc-full','alloc-block','alloc-cache','alloc-direct','alloc-large']):
            for n in (4096,100000,262144):
                print(json.dumps(scope['memory'](name,'high',n)),flush=True)
def counters(extra=False):
    code=(here/'other.py').read_text().split('def instrument():')[1]
    code=code[code.index('    shutil='):].split('if __name__')[0].split('\nif sys.')[0]
    code=re.sub(r'    for exe in .*?:\n        for s,n in .*?:\n',"""    for exe in ['probe-release','rust-val','index-val','tile-val','slim-val','full-val','block-val','direct-val','scan-val','fixed-val']:
        for s,n in ([('operands',4096)] if exe in ('fixed-val','scan-val') else [('high',4096),('bounded',4096),('fold',4096)]):
""",code)
    code=code.replace("p=W/(exe+'-counts')","p=N/(exe+'-counts')")
    if extra:code=code.replace("['probe-release','rust-val','index-val','tile-val','slim-val','full-val','block-val','direct-val','scan-val','fixed-val']","['slot-val','chunk-val']")
    exec('if True:\n'+code,globals())
def collect2():
    build_probes(True)
    memory(True)
    counters(True)
def census():
    code=(here/'host.py').read_text().split("if sys.argv[1]=='code'")[0].replace('int_add|','emit|attach|change|int_add|')
    exec(code,globals())
    for name in ['llvm-core','rust-native','ix55-native'.replace('ix55','index'),'tile-native','full-native','slim-native','block-native','cache-native','full-checked','outline-native','slot-native','chunk-native','slot-checked']:
        analyze(name)
if __name__=='__main__':
    for s in sys.argv[1:]:globals()[s]()
