"""Count exclusive instructions, ignoring call edges and inclusive tick-root artifacts."""
from audit import X,P,kinds,sp,os,Path,emit
import sys,gzip,re
diag=P.parent/'diag'
env=dict(os.environ,VALGRIND_LIB=str(diag/'usr/libexec/valgrind'))
from collections import Counter
import json,tempfile
def inspect(worker,key,n):
    diag=P.parent/'diag'
    env=dict(os.environ,VALGRIND_LIB=str(diag/'usr/libexec/valgrind'))
    tick='tick*' if worker=='matched-release' else '*timer::tick*'
    with tempfile.TemporaryDirectory(dir=X) as d:
        path=Path(d)/'profile'
        sp.run([diag/'usr/bin/valgrind','--tool=callgrind','--compress-strings=no','--compress-pos=no',
                '--dump-before='+tick,'--callgrind-out-file='+str(path),X/worker],
               input=f'{key} {n} 1 0\n',text=True,env=env,stdout=sp.DEVNULL,check=True)
        # Two clock helpers per inlined Rust tick but one exported C++ tick.
        files=list(Path(d).glob("profile.*"))
        assert len(files) in (8,16),len(files)
        chunks=[path.with_suffix('.'+str(i+1)).read_text()for i in range(len(files))]
        if len(files)==16:assert all('tick::ns' in t for t in chunks)
        data=chunks[len(files)//2].splitlines()
        assert not any(t.startswith('fn=transformlab::audit') for t in data)
        total=int(next(x for x in data if x.startswith('summary:')).split()[1])
        profile=Counter()
        skip=False
        for line in data:
            if line.startswith('fn='): name=line[3:]
            if line.startswith('calls='):skip=True
            if line[:1].isdigit():
                if not skip:profile[name]+=int(line.split()[1])
                skip=False
        assert sum(profile.values())==total,(worker,key,n,sum(profile.values()),total)
        print(json.dumps([worker,key,n,total,profile.most_common(18)]),flush=True)

def massif(worker,key,n):
    with tempfile.TemporaryDirectory(dir=X)as d:
        path=Path(d)/'profile'
        sp.run([diag/'usr/bin/valgrind','--tool=massif','--peak-inaccuracy=0.0','--massif-out-file='+str(path),X/worker],
            input=f'{key} {n} 1 0\n',text=True,env=env,stdout=sp.DEVNULL,check=True)
        snapshots=re.findall(r'mem_heap_B=(\d+)\nmem_heap_extra_B=(\d+)\n',path.read_text())
        peak=max((sum(map(int,p)),*p) for p in snapshots)
        print(worker,key,n,*peak,flush=True)
def diagrun():
    for k in kinds:
        for w in ('tx-page','tx-flat','tx-fixed-splice-reverse','tx-wide','tx-invalidate'):
            n=513 if w!='tx-invalidate' else 129
            _,h,out=emit(w,'run_'+k,n,3)
            print(w,k,n,*h,out)
    for k in kinds+['batch_chain','work_chain','audit_chain']:
        key=k if '_' in k else 'run_'+k
        for n,r in [(256,1),(2048,8)]:
            v=sp.run([X/'tx-alloc'],input=f'{key} {n} {r} 0\n',text=True,check=True,capture_output=True)
            print(v.stderr.rstrip())
def code():
    for name in ('page','checked','flat','fixed','splice','reverse','fixed-splice-reverse','flat-splice-reverse','key-fixed-splice-reverse','key-flat-splice-reverse'):
        path=X/name/'bench.ll.gz'
        if not path.exists():continue
        txt=gzip.open(path,'rt').read()
        # Static call sites survive inlining, so report both all and attributed roots.
        groups=[m.group(0) for m in re.finditer(r'^; [^\n]+\n; Function Attrs:[^\n]*\ndefine [^\n]*\n.*?^}',txt,re.S|re.M)]
        def counts(lines):
            return [len(lines),sum(t.count(' br i1 ') for t in lines),sum(len(re.findall(r'(?:call|invoke) [^\n]+panic_bounds_check',t)) for t in lines)]
        narrow=[t for t in groups if ('transformlab::' in t.splitlines()[0] or 'bench::' in t.splitlines()[0]) and 'oracle' not in t.splitlines()[0]]
        print(name,counts(groups),counts(narrow))
        for t in narrow:
            if counts([t])[2]:print(t.splitlines()[0],*counts([t])[1:])
        symbols=sp.check_output(['nm','-C','-S','--size-sort',X/('tx-'+name)],text=True)
        for t in symbols.splitlines():
            if re.search('transformlab::(Editor|Pool|Body|Module|AddEdit)|bench::(main|drive|client)',t):
                print(int(t.split()[1],16),t.split(' ',3)[-1])
if __name__=='__main__':
    for op in sys.argv[1:]:
        if op in ('code','diagrun'):globals()[op]()
        else:
            for worker in ('tx-profile','matched-release','tx-diagkey'):
                for key in ('chain','fan','cold','flow','many','mixed','join','calls'):
                    globals()[op](worker,'run_'+key,256 if op=='inspect' else 2048)
