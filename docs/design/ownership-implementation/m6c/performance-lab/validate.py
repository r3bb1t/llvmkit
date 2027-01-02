"""Untimed independent structural and semantic controls. Caller output is never executed as host source."""
from measure import W,sets,case,sp,Path,sys
import re,hashlib,tempfile
def expected(s,n):
    x,y=3,7
    mask=(1<<64)-1
    if s=='bounded':
        for _ in range(n):x,y=y,(x+y)&mask
        return y
    if s=='repeat':return (y<<n)&mask
    if s=='independent':return x+y
    if s=='literal':return (y+n*(n+1)//2)&mask
    if s=='fold':return n+7
    return (x*n+y)&mask
def check(one,two,trial,execute=True):
    assert '22.1.4' in sp.check_output(['llvm-as-22','--version'],text=True)
    print(one,two,trial,flush=True)
    with tempfile.TemporaryDirectory() as d:
        path=Path(d)/'body.ll'; bc=path.with_suffix('.bc')
        for (case,s,n,g,c),_ in sets(trial):
            outputs=[]
            for exe in (one,two):
                row=sp.check_output([W/exe,path],input=f'{s} {n} {g} {c}\n',text=True)
                count,uses,_=map(int,row.split()[:3])
                assert count==g*(1 if s=='fold' else n+1+((n-1)//c if s=='blocks' else 0)),row
                assert uses==g*(0 if s in ('literal','fold','repeat') else 1 if s=='bounded' else n),row
                ir=path.read_text()
                body=ir[ir.index("define "):].strip()
                assert body.count(" = add i64 ")==g*(0 if s=='fold' else n)
                outputs.append(body)
            assert outputs[0]==outputs[1],(case,n,outputs[0][:230],outputs[1][:230])
            sp.run(['llvm-as-22',path,'-o',bc],check=True)
            sp.run(['opt-22','-passes=verify','-disable-output',bc],check=True)
            if n*g<=4096 and n in (256,4096):
                sp.run(['verify-uselistorder-22',bc],stdout=sp.DEVNULL,check=True)
            ran=execute and n*g<=4096 and n in (256,4096)
            if ran:
                harness="""define i32 @main(){
                  %a=call i64 @f0(i64 3,i64 7)
                  %ok=icmp ne i64 %a, EXPECT
                  %r=zext i1 %ok to i32
                  ret i32 %r
                }""".replace("EXPECT",str(expected(s,n)))
                sp.run(['llvm-as-22','-o',bc],input=ir+"\n"+harness,text=True,check=True)
                for level in ('raw','O2'):
                    if level=='O2':sp.run(['opt-22','-passes=default<O2>',bc,'-o',bc],check=True)
                    sp.run(['lli-22',bc],check=True)
            print(case,n,g,c,count,uses,'run' if ran else 'verify',hashlib.sha256(body.encode()).hexdigest()[:16],flush=True)
if __name__=='__main__':check(*sys.argv[1:])
