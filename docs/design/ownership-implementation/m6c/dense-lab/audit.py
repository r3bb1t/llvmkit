from trials import *
import validate,hashlib
validate.sets=sets
def controls():
    for row in ['slim','full','block','large','direct']:
        args=[k for item in flags[row].split() for k in ('--cfg',item)]
        build('guard-'+row,source()+Path('control.rs').read_text(),'release',ir=False,extra=args+['--test','-Coverflow-checks=yes'])
        sp.run([W/('guard-'+row)],check=True)
    for k,(snippet,code) in enumerate([
     ('fn bad(mut b:Block){let p=b.slot().unwrap();b.load(p).unwrap();}','E0308'),
     ('fn bad(b:Block,x:Num){b.ret(x).unwrap();b.ret(x).unwrap();}'.replace('fn bad(b:Block,x:Num)',"fn bad<'p>(b:Block<'_,'p>,x:Num<'p>)"),'E0382'),
     ('fn bad(a:&mut Body,b:&mut Body){let x=a.id(0);a.visit(|p|b.visit(|mut q|{let v=p.resolve(x)?;q.add(v,v)?;Ok(())})).unwrap()}','E0521')]):
        p=N/'negative.rs';p.write_text((W/'full-native.rs').read_text()+snippet)
        res=sp.run(['rustc','--crate-name','negative','--edition=2024',p,'--emit=metadata','--extern','rustix='+str(dep('rustix','native')),'-L','dependency='+str(W/'cargo/native/deps'),'-o',N/'negative.rmeta'],capture_output=True,text=True)
        assert res.returncode and code in res.stderr,res.stderr
        print(k,code,res.stderr.splitlines()[0])
def body(name,s,n,chunk=None):
    f=N/'comparison.ll'
    row=sp.check_output([W/name,f],text=True,input=f'{s} {n} 1 {chunk or n}\n')
    return f.read_text().split('define ',1)[1].strip(),row.split()[:2]
def paired(x,y,s,n):
    a=body(x,s,n);b=body(y,s,n)
    assert a==b,(x,y,s,n,a[0][:180],b[0][:180],a[1],b[1])
    print(x,y,s,n,*a[1],hashlib.sha256(a[0].encode()).hexdigest()[:16],flush=True)
    return (N/'comparison.ll').read_text()+'\n'
def verify(ir,expr):
    bc=N/'program.bc'
    wrapper='define i32 @main(){\n'+expr+'\n%z=zext i1 %bad to i32\n ret i32 %z\n}'
    sp.run(['llvm-as-22','-o',bc],input=ir+wrapper,text=True,check=True)
    sp.run(['verify-uselistorder-22',bc],stdout=sp.DEVNULL,check=True)
    for level in ['verify','default<O2>']:
        sp.run(['opt-22','-passes='+level,bc,'-o',bc],check=True)
        sp.run(['lli-22',bc],check=True)
def models():
    for item in flags:
        for s in ('high','repeat','bounded','fold','literal'):paired('llvm-native',item+'-native',s,256)
    validate.check('llvm-native','full-native','match')
    validate.check('llvm-native','full-native','many')
    for s,k in [('mixed',6),('churn',0),('bind',3),('notes',3),('callback',3),('narrow',3)]:
        ir=paired('full-native','block-native',s,256)
        ty='i37' if s=='narrow' else 'i64'
        verify(ir,f'%v=call {ty} @f0({ty} 3,{ty} 7)\n%bad=icmp ne {ty} %v,{7+k*256}')
def actual():
    for mode in ('release','native'):
        for method in ('range','tile'):
            for s in ['high','bounded','repeat','independent','fold','literal','named','protected','dynamic','blocks']:
                paired('llvm-'+mode,method+'-'+mode,s,256)
        for (_,s,n,_,_),_ in sets('frontend'):
            ir=paired('wide-'+mode,'twide-'+mode,s,n)
            expected={'cmp':0,'call':n*3+7,'edit':n*3+7}.get(s,7)
            expr=f'%r=call i64 @f0(i64 3,i64 7)\n%bad=icmp ne i64 %r,{expected}'
            if s=='fp':expr=f'%r=call double @f0(double 3.0,double 7.0)\n%bad=fcmp une double %r,{n*3+7}.0'
            verify(ir,expr)
    for s in ['inst','reverse','operands']:paired('scan','tfixed',s,4096)
    for s,n in [('step',1),('linear',100),('alternate',1000),('linear',10000)]:
        ir=paired('basesteps','tilesteps',s,n)
        result=15 if s=='step' else 1+2*(n-3)-3*((n-2)//4 if s=='alternate' else 0)
        verify(ir,f'%r=call i32 @lifted()\n%bad=icmp ne i32 %r,{result}')
def last():
    for s in ['operands','reverse','inst']:paired('scan','borrow',s,4096)
    for n in (100,1000,10000):
        ir=paired('baseloops','tileloops','loop',n)
        verify(ir,f'%r=call i32 @lifted()\n%bad=icmp ne i32 %r,{(n-6)*15}')
    for name in ('slot-native','chunk-native','tight-native'):
        validate.check('llvm-native',name,'match')
    validate.check('llvm-native','slot-native','many')
    for exe in ('outline','thin','pgo'):
        for s in ('high','bounded','repeat','fold','literal'):paired('llvm-native',exe+'-native',s,4096)
if __name__=='__main__':
    for name in sys.argv[1:]:globals()[name]()
