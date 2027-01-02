"""Fault containment experiment. This creates a separate, deliberately broken library."""
from pathlib import Path
import subprocess as sp,os,shutil
X=Path(os.environ['X'])
for f in ('audit.rs','oracle.rs','binary.rs'):shutil.copy2(f,X/f)
source=Path('graph.rs').read_text()
a=source.index('    pub fn run(')
b=source.index('    pub fn live',a)
owned=source[a:b].replace('fn run(', 'fn by_value(').replace('FnMut(&mut Editor','FnMut(Editor').replace('pass(&mut e)?','pass(e)?')
src=source[:b]+owned+source[b:]
point='self.pool.rauw(k, to);'
assert src.count(point)==1
broken=src.replace(point,point+' std::panic::resume_unwind(Box::new(0u8));')
f=X/'inj.rs';f.write_text(broken)
lib=X/'libedge.rlib'
sp.run(['rustc','--edition=2024','--crate-name','edge','--crate-type=rlib','--cfg','splice',f,'-o',lib],check=True)
program="""use edge::*;
use std::panic::{catch_unwind,AssertUnwindSafe};
fn suspect(mut e: Editor<'_>){
    let a=e.next_add().unwrap();
    let(x,_)=a.operands();
    a.replace_with(x);
}
fn main()->Result<()>{
    let mut m=Module::fixture(Shape::Chain,3)?.verify()?;
    // Only the injected copy can reach the interrupted state here.
    m.run(|e|{
        assert!(catch_unwind(AssertUnwindSafe(||{
            let a=e.next_add().unwrap();let(x,_)=a.operands();a.replace_with(x);
        })).is_err());
        assert!(e.instructions().count()>0);
        e.dead_code();
        Ok(())
    })?;
    m.audit()?;
    println!("rejected design: after an interior catch a borrowed editor still let the pass inspect and clear pending");
    let mut q=Module::fixture(Shape::Chain,3)?.verify()?;
    let ans=q.by_value(|e|{
        assert!(catch_unwind(AssertUnwindSafe(||suspect(e))).is_err());
        // REUSE
        Ok(())
    });
    assert_eq!(ans,Err(Error::Interrupted));
    assert_eq!(q.audit(),Err(Error::Interrupted));
    println!("consuming boundary: an interior catch has no editor and owner remains quarantined");
    Ok(())
}
"""
for negative in (False,True):
    f=X/'edgecase.rs';f.write_text(program.replace('// REUSE','let _=e.instructions();') if negative else program)
    exe=X/'edgecase'
    r=sp.run(['rustc','--edition=2024','--extern','edge='+str(lib),f,'-o',exe],capture_output=True,text=True)
    if negative:
        assert r.returncode and 'E0382' in r.stderr
        print(r.stderr.splitlines()[0])
    else:
        assert r.returncode==0,r.stderr
        sp.run([exe],check=True)
