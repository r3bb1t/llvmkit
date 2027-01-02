"""One-off allocation, RSS and modeled instruction probes. No such hooks enter the paired runs."""
from trials import *
import profile
W=P.parent
driver=U/'proof'/Path.cwd().relative_to(Path.cwd().parents[4])/'bench.rs'
def build():
    # Match the earlier profiler but select the exact copy and its libc clock features.
    s=Path('../pass-lab/profile.py').read_text()
    block=s[s.index('    s=Path(\'bench.rs\')'):s.index("    for kind in ['kit','all']:compile_probe")]
    block=block.replace("Path('bench.rs')","driver")
    env=dict(driver=driver)
    import textwrap
    # Controlled, versioned sibling script contains only the measurement hooks.
    exec("def hooks():\n"+block+"    return s\ns=hooks()",env)
    src=env['s'].replace('../performance-lab/src/timer.rs',str(Path('../performance-lab/src/timer.rs').resolve()))
    f=U/'diagnostic.rs'
    f.write_text(src)
    deps=W/'cargo/release/deps'
    args=['rustc','--crate-name','diagnostic','--edition=2024','-Copt-level=1','-L','dependency='+str(deps)]
    for lib in ['llvmkit_ir','llvmkit_transforms','llvmkit_asmparser','rustix']:
        def eligible(p):
            k=p.stem[3:]
            if lib=='rustix':
                import json
                return 'use-libc' in json.loads((deps.parent/'.fingerprint'/k/'lib-rustix.json').read_text())['features']
            return str(U/'proof/crates') in p.with_name(k+'.d').read_text()
        sel=max((q for q in deps.glob('lib'+lib+'-*.rlib') if eligible(q)),key=lambda a:a.stat().st_mtime)
        args+=['--extern',lib+'='+str(sel)]
    sp.run([*args,'--extern','stats_alloc='+str(W/'libstats_alloc.rlib'),f,'-o',P/'carry-diag'],check=True)
def run():
    import inspect,contextlib
    for op,k,rows in [(profile.mem,'heap',[('pipe_many',64,1),('pipe_shared',64,1),('pipe_edge',64,1),('pipe_fallback',16,1)]),(profile.counters,'events',[('pipe_many',16,1),('pipe_shared',16,1),('pipe_edge',16,1)])]:
        fn=inspect.getsource(op).replace("'kit','all','ref'","'kit','all','carry','ref'").replace("'kit-val','all-val','ref-diag'","'kit-val','all-val','carry-val','ref-diag'").replace("'second' if tasks","'pass-rewrite' if tasks")
        env=dict(profile.__dict__)
        exec(fn,env)
        with open('evidence/'+k+'.jsonl','w')as f,contextlib.redirect_stdout(f): env[op.__name__](rows)
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
