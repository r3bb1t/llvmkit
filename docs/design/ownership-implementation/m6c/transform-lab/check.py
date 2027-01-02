"""Only the injected library copy in the scratch directory has a fault hook."""
from pathlib import Path
import os,subprocess as sp,shutil
X=Path(os.environ['X'])
for f in ('audit.rs','oracle.rs','binary.rs'):shutil.copy2(f,X/f)
for name,opts in [('debug',['-Copt-level=0']),('checked',['-Copt-level=3','-Coverflow-checks=yes']),('flat',['-Copt-level=2','--cfg','flat']),('fused',['--cfg','fixed','--cfg','reverse','--cfg','splice','-Copt-level=3','-Coverflow-checks=yes']),('flatfast',['--cfg','flat','--cfg','reverse','--cfg','splice','-Copt-level=2']),('fault',['--cfg','splice','--cfg','testfault','-Copt-level=1'])]:
    source=Path('graph.rs').read_text()
    if name=='fault':
        at='self.pool.rauw(k, to);'
        assert source.count(at)==1
        source=source.replace(at,at+' std::panic::resume_unwind(Box::new(0u8));')
    f=X/'injected.rs'
    f.write_text(source)
    lib=X/'libtransformlab.rlib'
    rust=['rustc','--edition=2024',*opts]
    sp.run([*rust,'--cfg','feature="oracle"','--crate-name','transformlab','--crate-type=rlib',f,'-o',lib],check=True)
    sp.run([*rust,'--extern','transformlab='+str(lib),'checks.rs','-o',X/'test'],check=True)
    print(name,flush=True)
    sp.run([X/'test'],check=True)
