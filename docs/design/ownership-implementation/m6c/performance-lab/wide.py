from compile import *
from measure import run
import tempfile,hashlib
def validate(profile):
    with tempfile.TemporaryDirectory() as d:
        path=Path(d)/'body.ll'; bc=path.with_suffix('.bc')
        for (_,s,n,_,_),_ in sets('wide'):
            bodies=[];results=[]
            for exe in ['wide-'+profile,'wrust-'+profile,'iwide-'+profile]:
                raw=sp.check_output([W/exe,path],input=f'{s} {n} 1 {n}\n',text=True,env=dict(os.environ,LK_ABLATION='55'))
                ir=path.read_text()
                results.append(raw.split()[:2])
                bodies.append(ir[ir.index('define '):].strip())
                sp.run(['llvm-as-22',path,'-o',bc],check=True)
            assert results.count(results[0])==3 and bodies.count(bodies[0])==3,(results,s,n)
            sp.run(['opt-22','-passes=verify','-disable-output',bc],check=True)
            sp.run(['verify-uselistorder-22',bc],check=True,stdout=sp.DEVNULL)
            executed=n<=512
            if executed:
                expected={'cmp':0,'call':n*3+7,'edit':n*3+7}.get(s,7)
                check=f'%r=call i64 @f0(i64 3,i64 7)\n%bad=icmp ne i64 %r,{expected}'
                if s=='fp':
                    check=f'%r=call double @f0(double 3.0,double 7.0)\n%bad=fcmp une double %r,{n*3+7}.0'
                stub='define i32 @main(){\n'+check+'\n%v=zext i1 %bad to i32\nret i32 %v\n}'
                sp.run(['llvm-as-22','-o',bc],input=ir+'\n'+stub,text=True,check=True)
                for level in ('raw','O2'):
                    if level=='O2':sp.run(['opt-22','-passes=default<O2>',bc,'-o',bc],check=True)
                    sp.run(['lli-22',bc],check=True)
            print(profile,s,n,*results[0],hashlib.sha256(bodies[0].encode()).hexdigest()[:16],executed,flush=True)
for p in ('release','native'):
    if sys.argv[1]=='build':
        sp.run(['bash','cpp.sh',p,'wide'],check=True)
        for tag,fork in [('wrust',False),('iwide','index')]:build(tag+'-'+p,Path('wide.rs').read_text(),p,fork=fork)
        validate(p)
    if sys.argv[1]=='measure':
        for name in ['wrust','iwide']:run('wide',p,'wide-'+p,name+'-'+p)
