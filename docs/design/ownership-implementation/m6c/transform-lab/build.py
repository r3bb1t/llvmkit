"""Direct downstream crate compilation to avoid a whole-workspace build."""
from pathlib import Path
import subprocess as sp,os,sys,json,time,resource
X=Path(os.environ['X'])
W=X.parent
def build(name):
    diagnostic=name in ('profile','alloc','diagkey')
    deps=W/'cargo'/('release' if diagnostic else 'native')/'deps'
    def usable(p):
        cfg=deps.parent/'.fingerprint'/p.stem[3:]/'lib-rustix.json'
        return diagnostic==('use-libc' in json.loads(cfg.read_text())['features'])
    lib=max((p for p in deps.glob('librustix-*.rlib') if usable(p)),key=lambda p:p.stat().st_mtime)
    flags=['--edition=2024','-Ccodegen-units=1','-Copt-level='+('1' if diagnostic or name=='release' else '3')]
    if not diagnostic and name!='release':flags+=['-Ctarget-cpu=native']
    if name in ('checked','profile','diagkey'):flags+=['-Coverflow-checks=yes']
    if name=='diagkey':flags+=['--cfg','key','--cfg','fixed','--cfg','reverse','--cfg','splice']
    for k in name.split('-'):
        if k in ['xonly','flat','wide','tiny','linked','invalidate','unfused','lazy','key','fixed','splice','reverse']:
            flags+=['--cfg',k]
    folder=X/name;folder.mkdir(exist_ok=True)
    libpath=folder/'libtransformlab.rlib'
    rust=['rustc',*flags]
    front=[*rust,'--cfg','feature="oracle"','--crate-name','transformlab','--crate-type=rlib','graph.rs','-o',libpath]
    back=[*rust,'-L','dependency='+str(deps),'--extern','rustix='+str(lib),'--extern','transformlab='+str(libpath)]
    if not diagnostic and name not in ('release','nolto'):back+=['-Clto=fat']
    if name=='alloc':back+=['--cfg','alloc_stats','--extern','stats_alloc='+str(W/'libstats_alloc.rlib')]
    path=X/('tx-'+name)
    back+=['bench.rs','--emit=link,asm,llvm-ir','--out-dir',folder]
    times=[]
    for args in [front,back]:
        start=time.monotonic()
        sp.run(args,check=True)
        times.append(round(time.monotonic()-start,3))
    (folder/'bench').replace(path)
    size=sp.check_output(['size',path],text=True).splitlines()[1].split()
    print(name,*times,resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,libpath.stat().st_size,path.stat().st_size,*size[:3],flush=True)
if __name__=='__main__':
    for name in sys.argv[1:]:build(name)
