"""Closed-program data point. This copied library is valid only for the hardwired driver."""
from run import *
from inputs import source
from audit import norm,execute
import shutil
def prepare():
    root=Path.cwd().parents[4]
    dst=P/'window'
    shutil.copytree(P/'all',dst,ignore=shutil.ignore_patterns('docs','.git','target'))
    src=dst/'crates/llvmkit-ir/src'
    with open(src/'verifier.rs','a')as f:f.write("""
pub(crate) fn verify_local_fixture<'m,B:ModuleBrand+'m>(fun:crate::pass_context::FunctionView<'m,B>)->IrResult<()>{
    let m=fun.module();
    m.core_ref().require_coherent()?;
    if !m.verified_for_pass(){
        Verifier::<B>::new(m).visit_function(fun.as_function())?;
        m.close_fixture();
    }
    Ok(())
}
""")
    with open(src/'module.rs','a')as f:f.write("""
impl<'m,B:ModuleBrand+'m> ModuleView<'m,B>{
    pub(crate) fn close_fixture(self){self.restore_verified_for_pass()}
}
""")
    def replace(file,a,b):
        s=file.read_text()
        assert s.count(a)==1,a
        file.write_text(s.replace(a,b))
    a='        fam.invalidate_after_edit(function, before, &pa)?;'
    replace(src/'pass_manager.rs',a,a+'\n        crate::verifier::verify_local_fixture(function)?;')
    path=dst/Path.cwd().relative_to(root)
    path.mkdir(parents=True)
    (path.parent/'performance-lab/src').mkdir(parents=True)
    shutil.copy2('../performance-lab/src/timer.rs',path.parent/'performance-lab/src/timer.rs')
    for f in ['Cargo.toml','Cargo.lock','bench.rs']:shutil.copy2(f,path/f)
    # No arbitrary IR, callbacks, pass parser text or flags supplied by the caller.
    fixed=source('clean',3,0).replace('@f0','@f#')
    replace(path/'bench.rs','    let t0 = tick();','''
    assert!(matches!(key,"pipe_many"|"static_many") && reps==1 && n>0);
    let expected=(0..n).map(|k|r"'''+fixed+'''".replace("#",&k.to_string())).collect::<String>();
    assert_eq!(text,expected.as_bytes());
    drop(expected);
    let t0=tick();''')
    # Additionally force a whole-module exit check even for the last local result.
    replace(path/'bench.rs','    let t4 = tick();','    let t4=tick();\n    let m=m.verify()?.unverify();')
def build():
    path=P/'window'/Path.cwd().relative_to(Path.cwd().parents[4])
    sp.run(['cargo','build','--profile','native','--locked','-j2'],cwd=path,check=True,env=dict(os.environ,RUSTFLAGS='-Ctarget-cpu=native'))
    shutil.copy2(P.parent/'cargo/native/passlab',P/'window-native')
def check():
    for k in ('pipe_many','static_many'):
        for n in (1,16,128,512):
            out=[]
            for w in ('window-native','ref-native','all-native'):
                path=P/(w+'.win.ll')
                sp.run([P/w,path],input=f'{k} {n} 1 0\n',text=True,stdout=sp.DEVNULL,check=True)
                sp.run(['verify-uselistorder-22',path],stdout=sp.DEVNULL,check=True)
                out.append((norm(path),execute(path)))
            assert out[0]==out[1]==out[2] and out[0][0].count('ret i64')==n
            print(k,n,'all bodies identical, execution',out[0][1])
def quiet():timing("quiet")
def timing(prefix=""):
    c=[]
    more('pipe_many static_many',[4,16,64],1,8,to=c)
    more('pipe_many',[128],1,2,to=c)
    measure(prefix+'localcheck','all-native','window-native',c)
    more('pipe_many',[512,1024],1,4,to=c)
    measure(prefix+'bounded','ref-native','window-native',c)
if __name__=='__main__':
    for name in sys.argv[1:]:globals()[name]()
