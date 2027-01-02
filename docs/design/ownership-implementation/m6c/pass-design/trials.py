"""Paired workers on common textual inputs. Work outside action is still measured."""
import sys
sys.path.insert(0,'../pass-lab')
from run import P,sp,os,more,measure
from audit import norm,execute
from pathlib import Path
import hashlib,ast,re
U=Path(os.environ['U'])
def generate():
    for n in (1,4,16,64,128,512):
        for key in ('shared','fallback','edge'):
            a=['@weight = global i64 13\n'] if key=='shared' else []
            for j in range(n):
                fun=[f'define i64 @f{j}(i64 %x, i64 %y) {{','entry:']
                seed='xor' if key=='fallback' else 'add'
                fun.extend([f'%seed = {seed} i64 2, 3','%dead = sub i64 %x, %y','%u = add i64 %seed, %x'])
                if key=='shared':
                    # One global, shared direct callee, differing bodies.
                    fun.extend(['%w = load i64 , ptr @weight','%v = add i64 %u, %w'])
                    if j+1<n:fun.append(f'%t = call i64 @f{n-1}(i64 %v, i64 %y)')
                    else:fun.append('%t = add i64 %v, %y')
                elif key=='edge':
                    fun.extend(['%c = icmp eq i64 %x, 0','br i1 %c, label %a, label %b','a:',
                        '%w = add i64 %y, %u','br label %join','b:','%v = sub i64 %y, %u','br label %join','join:',
                        '%t = phi i64 [ %w, %a ], [ %v, %b ]'])
                else:fun.append('%t = add i64 %u, %y')
                fun+=['ret i64 %t','}']
                a.append('\n'.join(fun)+'\n')
            (P/f'inputs/{key}{n}.ll').write_text(''.join(a))
def check():
    for key in ('many','shared','fallback','edge'):
        for n in (1,4,16,64):
            answers=[]
            base=P/f'inputs/{key}{n}.ll'
            expected=execute(base)
            for w in ['carry-native','kit-native','ref-native']:
                f=U/f'{w}.{key}{n}.ll'
                z=sp.run([P/w,f],input=f'pipe_{key} {n} 1 0\n',text=True,capture_output=True)
                assert z.returncode==0,(key,n,w,z.stderr[-900:])
                if w=='carry-native':
                    before,after=ast.literal_eval('['+z.stderr.strip().replace('] [','],[')+']')
                    counts=[b-a for a,b in zip(before,after)]
                sp.run(['verify-uselistorder-22',f],stdout=sp.DEVNULL,check=True)
                actual=execute(f)
                assert actual==expected,(key,n,w)
                answers.append(hashlib.sha256(norm(f).encode()).hexdigest()[:16])
            print(key,n,counts,expected,*answers,flush=True)
            assert len(set(answers))==1,(key,n)
def speed():
    a=[]
    more('pipe_many pipe_shared pipe_edge',[4,16,64],1,8,to=a)
    more('pipe_fallback',[16],1,6,to=a)
    more('pipe_many',[128],1,4,to=a)
    more('static_many',[16,64],1,6,to=a)
    measure('book','kit-native','carry-native',a)
    b=[v for v in a if v[0] in ('pipe_many','static_many')]
    more('pipe_many',[512],1,4,to=b)
    measure('prior','window-native','carry-native',b)
    more('pipe_shared pipe_edge pipe_many',[512],1,4,to=a)
    measure('upstream','ref-native','carry-native',a)
    measure('rebuilt','ref-core','carry-native',[v for v in a if v[1]==64])
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
