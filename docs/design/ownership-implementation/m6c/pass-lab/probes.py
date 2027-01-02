"""Additional open-layout motion, shareability and compiler-fixture checks."""
from profile import *
from audit import norm
import re
def moves():
    pre=Path('bench.rs').read_text().split('fn query(')[0]
    compile_probe('kit',pre+Path('motion.rs').read_text(),'motion')
def cppmove():
    a=Path('change.cpp').read_text()
    b=a[:a.index(' ifstream')]+"""
 LLVMContext ctx;
 auto m=make_unique<Module>("move",ctx);
 auto ty=Type::getInt32Ty(ctx);
 auto f=Function::Create(FunctionType::get(ty,{ty},false),GlobalValue::ExternalLinkage,"f",m.get());
 auto e=BasicBlock::Create(ctx,"entry",f);
 IRBuilder<> b(e);
 for(int j=0;j<n;++j)b.CreateAdd(f->getArg(0),b.getInt32(j));
 t[1]=tick();
 auto first=&e->front(); vector<Instruction*> v; for(auto &i:*e)if(&i!=first)v.push_back(&i);
 b.CreateRet(f->getArg(0)); t[2]=tick(); t[3]=tick();
 for(auto i:v)i->moveBefore(*e,first->getIterator());
 t[4]=tick();
 if(verifyModule(*m,&errs()))return 5;
 """+a[a.index(' t[5]=tick();'):]
    (P/'move.cpp').write_text(b)
    script=Path('ref.sh').read_text().replace('ref.cpp','"$P/move.cpp"').replace('ref-$mode','cpumove')
    sp.run(['bash','-c',script,'_','release'],check=True)
def sharing():
    p=P/'deny.rs'
    p.write_text("""use llvmkit_ir::*;fn check<T:Sync>(){} fn main(){check::<Module<DynBrand,Verified>>();}""")
    a=sp.run(['rustc','--edition=2024','--emit=metadata','--error-format=short','-L','dependency='+str(W/'cargo/release/deps'),'--extern','llvmkit_ir='+str(dep('llvmkit_ir','kit')),p,'-o',P/'deny.rmeta'],capture_output=True,text=True)
    assert a.returncode and 'E0277' in a.stderr,a.stderr
    print('\n'.join(a.stderr.splitlines()[:3]))
    t=(P/'slot.rs').read_text()
    pattern='uses += read(opaque(&g), task, n, &ids)?;'
    repl="""
            let pair=std::thread::scope(|ctx|->Result<(usize,usize)>{
                let u=ctx.spawn(||read(&g,"users",n,&ids));
                let b=read(&g,"fixed",n,&ids)?;
                Ok((u.join().map_err(|_|Interrupted)??,b))
            })?;
            assert_eq!(pair,(n,n*2+1));
            uses+=pair.0+pair.1;"""
    assert pattern in t
    src=P/'parallel.rs'
    src.write_text(t.replace(pattern,repl))
    lib=max((W/'cargo/native/deps').glob('librustix-*.rlib'),key=lambda f:f.stat().st_mtime)
    sp.run(['rustc','--crate-name','readers','--edition=2024','-Copt-level=2','-L','dependency='+str(lib.parent),'--extern','rustix='+str(lib),*[v for k in ['directory','ordered','typed','custom'] for v in ['--cfg',k]],src,'-o',P/'parallel'],check=True)
    print(sp.check_output([P/'parallel'],input="pair_add 4096 4 0\n",text=True))
def same():
    def clean(f):
        txt=norm(f)
        groups=dict(re.findall(r'^attributes (#\d+) = (.*)$',txt,re.M))
        return sorted(re.sub(r'#\d+',lambda m:groups[m[0]],v) for v in re.findall(r'^(?:define .*?^}|declare [^\n]*)',txt,re.M|re.S))
    for k,n,bins in [('pair',64,['motion','cpumove']),('pipe_rust',1,['kit-native','ref-native','all-native'])]:
        outs=[]
        for w in bins:
            f=P/(w+'.inspect.ll')
            sp.run([P/w,f],input=f'{k} {n} 1 0\n',text=True,check=True,stdout=sp.DEVNULL)
            sp.run(['verify-uselistorder-22',f],stdout=sp.DEVNULL,check=True)
            outs.append(clean(f))
        print(k,n,len(outs[0]),'same definitions with attributes',all(v==outs[0] for v in outs))
        assert outs[0] and all(v==outs[0] for v in outs)
def timing():
    c=[]
    more('pair',[16,256,4096],1,12,to=c)
    measure('motion','cpumove','motion',c)
if __name__=='__main__':
    for name in sys.argv[1:]:globals()[name]()
