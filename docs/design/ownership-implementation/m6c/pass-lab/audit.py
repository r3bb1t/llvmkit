"""Count and answer screen in run.py. Check canonical IR, uses and execution separately."""
from run import *
import re,hashlib
def norm(f):
    b=sp.check_output(['opt-22','-passes=verify','-S',f,'-o','-'],text=True)
    return '\n'.join(l.split(';')[0].strip() for l in b.splitlines() if not l.startswith(('source_filename',';')) and l.split(';')[0].strip())
def execute(f):
    body=f.read_text()
    name='f0' if '@f0(' in body else re.search(r'define .*?@(\w+mix\w+)\(',body)[1]
    # One executable per output. Return digest through process exit code.
    values=[]
    for a,b in [(4,9),(-7,32),(0,0)]:
        main=f"""\ndefine i32 @main() {{
 %r = call i64 @{name}(i64 {a}, i64 {b})
 %h = lshr i64 %r, 32
 %v = xor i64 %r, %h
 %t = trunc i64 %v to i32
 ret i32 %t
}}
"""
        res=sp.run(['lli-22','-'],input=body+main,text=True,stderr=sp.PIPE)
        assert not res.stderr and res.returncode>=0,res.stderr
        values.append(res.returncode)
    return values
def compare():
    for task,n in [('dce_dead',256),('dce_star',256),('simp_prop',128),('pipe_fan',128),('dompipe_clean',64),('pipe_many',16),('static_clean',16),('dompipe_diamond',16),('pipe_mem',32),('pipe_nest',64),('pipe_rust',1),('vermem_mem',16),('fixed_add',128)]:
        shape=task.split('_')[1]
        inp=P/'inputs'/f'{shape}{n}.ll'
        expected=execute(inp)
        sigs=[]
        for worker in ('ref-release','kit-release','all-release'):
            f=P/(worker+'.check.ll')
            out=sp.check_output([P/worker,f],input=f'{task} {n} 1 0\n',text=True)
            data=norm(f)
            sp.run(['verify-uselistorder-22',f],stdout=sp.DEVNULL,check=True)
            actual=execute(f)
            assert actual==expected,(task,worker,actual,expected)
            sigs.append(hashlib.sha256(data.encode()).hexdigest()[:16])
        print(task,n,expected,*sigs,len(set(sigs))==1,flush=True)
        if len(set(sigs))!=1:
            import difflib
            print('\n'.join(list(difflib.unified_diff(*[norm(P/(v+'.check.ll')).splitlines() for v in ['ref-release','kit-release']]))[:15]))
def limits():
    f=P/'inputs/unsupported1.ll'
    sp.run(['rustc','--crate-type=lib','-Clink-dead-code','-O','--edition=2024','--emit=llvm-ir','intrinsics.rs','-o',f],check=True)
    for task in ('simp_ident','pipe_mixed','pipe_unsupported'):
        for worker in ('ref-release','kit-release'):
            p=sp.run([P/worker],input=f'{task} {1 if task.endswith("unsupported") else 8} 1 0\n',capture_output=True,text=True)
            print(task,worker,p.returncode,p.stdout.split()[:2],p.stderr.strip()[:235])
if __name__=='__main__':limits();compare()
