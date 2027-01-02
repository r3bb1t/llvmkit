"""One change in a second isolated copy. Same native driver, registration and invalidation."""
from repeat import *
import shutil
base=U/'narrow'
target=base/bridge.path.relative_to(bridge.dst)
def prepare():
    # Share immutable fixture files. Only the two changed files get independent copies.
    unit='crates/llvmkit-ir/src/pass_manager/analysis_manager.rs'
    control=bridge.path/'Cargo.toml'
    def clone(a,b):
        if Path(a) in (control,bridge.dst/unit):return shutil.copy2(a,b)
        return os.link(a,b)
    shutil.copytree(bridge.dst,base,copy_function=clone)
    p=target/'Cargo.toml'
    p.write_text(p.read_text()+'\n[lib]\npath="nop.rs"\n')
    (target/'nop.rs').write_text('#![forbid(unsafe_code)]\n')
    p=base/unit
    t=p.read_text()
    i=t.index('        self.results.retain(|key, entry| {')
    j=t.index('        let mut run = FunctionInvalidationRun',i)
    assert 'key.2 != function_slot' in t[i:j]
    p.write_text(t[:i]+"""
        // A result is installed only through a registered provider. Registration
        // changes clear results. Visit the intersection for this owner/function.
        // Fall back to the original order when the registry would cost more.
        let mut active=Vec::new();
        let cached:Vec<(TypeId,&'static str)> = if self.results.len()>self.analyses.len()
           && active.try_reserve(self.analyses.len()).is_ok() {
            for id in self.analyses.keys(){
                let key=(module_id,*id,function_slot);
                if let Some(entry)=self.results.get(&key){
                    if entry.revision==current
                        ||(entry.revision==before && before.same_shared_state(current)){
                        active.push((*id,entry.ops.analysis_name()));
                    }else{self.results.remove(&key);}
                }
            }
            active
        }else{
"""+t[i:j].replace("let cached: Vec<(TypeId, &'static str)> = self","self").replace('.collect();','.collect()')+"        };\n"+t[j:])
def build():
    sp.run(['cargo','build','--profile','native','--lib','--locked','-j2'],cwd=target,check=True,env=dict(os.environ,RUSTFLAGS='-Ctarget-cpu=native'))
    compile_driver(U/'series.rs','narrow',base)
def check():
    from collections import Counter
    for task in ('pipe','dompipe'):
        for shape in ('many','shared','edge','fallback'):
            for r in (1,8):
                out=[]
                for name in ('series','narrow'):
                    f=U/(name+'.ll')
                    a=sp.run([P/name,f],input=f'{task}_{shape} 64 {r} 0\n',text=True,capture_output=True,check=True)
                    sp.run(['verify-uselistorder-22',f],stdout=sp.DEVNULL,check=True)
                    assert execute(f)==execute(P/f'inputs/{shape}64.ll')
                    out.append((a.stdout.split()[:2],norm(f),Counter(a.stderr.splitlines())))
                assert out[0]==out[1]
                print(task,shape,r,out[0][0],dict(out[0][2]),flush=True)
def timing():
    c=[]
    more('pipe_many dompipe_many',[16,64],1,8,to=c)
    more('pipe_many dompipe_many',[128,512,1024],1,4,to=c)
    more('pipe_many dompipe_many',[64,512],8,4,to=c)
    more('dompipe_shared dompipe_edge',[512],1,4,to=c)
    measure('bucket','series','narrow',c)
    measure('fastref','ref-native','narrow',[v for v in c if v[2]==1])
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
