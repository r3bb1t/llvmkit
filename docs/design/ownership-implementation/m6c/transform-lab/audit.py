"""Oracle. Text canonicalization, independent LLVM verifier, use list checks and execution."""
from pathlib import Path
import os,subprocess as sp,sys,hashlib
X=Path(os.environ['X'])
P=Path(os.environ['P'])
kinds='many chain fan cold calls join flow mixed'.split()
def emit(w,key,n,r=1):
    f=X/(w+'.ll')
    bin=X/w if (X/w).exists()else P/w
    v=sp.run([bin,f],input=f'{key} {n} {r} 0\n',text=True,capture_output=True)
    assert v.returncode==0,(w,key,n,v.stderr)
    return (f,tuple(v.stdout.split()[:2]),v.stderr.strip())
def canonical(f):
    ret=sp.check_output(['opt-22','-passes=verify','-S',f,'-o','-'],text=True)
    return '\n'.join(l.split(';')[0].strip() for l in ret.splitlines() if not l.startswith(('source_filename',';')) and l.split(';')[0].strip())
def execute(f):
    # Check all mixed shape representatives with low, negative and wrapping inputs.
    raw=f.read_text().replace('declare i64 @echo(i64)','define i64 @echo(i64 %v) { ret i64 %v }')
    count=raw.count('define i64 @f')
    lines=['define i32 @main() {']
    start='0';i=0
    for j in range(min(count,4)):
        for a,b in [(4,9),(-7,32),(0,0),(2**63-1,2**62+5)]:
            lines += [f'%r{i}=call i64 @f{j}(i64 {a}, i64 {b})',f'%d{i}=mul i64 {start}, 37',f'%u{i}=add i64 %d{i}, %r{i}']
            start=f'%u{i}';i+=1
    lines+=['%hi=lshr i64 '+start+', 32','%total=xor i64 %hi, '+start,'%t=trunc i64 %total to i32','ret i32 %t','}']
    z=sp.run(['lli-22','-'],text=True,input=raw+'\n'+'\n'.join(lines)+'\n',capture_output=True)
    assert z.returncode>=0 and not z.stderr,(f,z.stderr)
    return z.returncode
def verify(f):
    sp.run(['verify-uselistorder-22',f],stdout=sp.DEVNULL,check=True)
    return canonical(f),execute(f)
def compare():
    for k in kinds:
        for n in [2,17,90]:
            prev=None
            for w in ['matched-core','tx-page']:
                f,h,_=emit(w,'run_'+k,n,3)
                after,v=verify(f)
                before,u=verify(Path(str(f)+'.before'))
                assert u==v
                if prev:
                    assert prev==(h,before,after,v),(w,k,n,h)
                prev=(h,before,after,v)
            print(k,n,*h,u,v,*(hashlib.sha256(t.encode()).hexdigest()[:14] for t in (before,after)),flush=True)
    for n in (4,16,64,128):
        f,h,_=emit('tx-xonly','pipe_many',n)
        assert canonical(Path(str(f)+'.before'))==canonical(P/f'inputs/many{n}.ll')
        a=verify(f)
        for w in ('kit-native','narrow','ref-core','ref-native'):
            f,b,_=emit(w,'pipe_many',n)
            assert b==h and a==verify(f),(n,w)
        print('production pair',n,h,a[1])
def variants():
    for k in kinds:
        for n in (31,128,513):
            w='matched-core'; f,h,_=emit(w,'run_'+k,n,2)
            v=canonical(f)
            for w in ('page','flat','wide','linked','tiny','invalidate','release','checked','splice','fixed','reverse','fixed-splice-reverse','flat-splice-reverse'):
                f,a,_=emit('tx-'+w,'run_'+k,n,2)
                assert a==h and canonical(f)==v,(k,n,w)
            print('13 builds',k,n,*h,flush=True)
    for mode in ('work','role','dynamic','split','audit','batch'):
        for k in ('chain','fan','calls','join'):
            f,h,_=emit('tx-page',mode+'_'+k,127,3)
            z,b,_=emit('matched-core','run_'+k,127,3)
            assert canonical(f)==canonical(z)
            print(mode,k,h,flush=True)
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
