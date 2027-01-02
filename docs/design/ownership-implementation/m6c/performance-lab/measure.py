"""Fresh workers per session. A request always includes a new owner and its teardown."""
from pathlib import Path
import os,random,gzip,csv,subprocess as sp,sys,time
W=Path(os.environ['W'])
PHASES='init emit finish audit verify print drop'.split()
COLS='trial profile allocator session cpu pair order side impl case shape n groups chunk count uses bytes'.split()+[s+'_'+t for s in PHASES for t in ('wall','cpu')]
def case(name,n,g=1,c=None,s=None):
    return (name,s or name,n,g,c or n)
def sets(which):
    primary=['high','named','protected','dynamic']
    if which=='lift':return [(case('step',1),100)]
    if which=='quiet':return [(case(s,n),40 if n<=4096 else 4) for n in (256,4096,32768,100000) for s in ('high','bounded','independent','repeat')]
    if which=='tight':return [(case(s,n),40 if n<=4096 else 4) for n in (256,4096,100000) for s in ('high','bounded','repeat')]
    if which=='scans':return [(case(s,n),12 if n<=4096 else 4) for n in [256,4096,32768] for s in ['inst','operands','reverse']]
    if which=='stride':return [(case(s+str(k),n),12 if n==4096 else 4) for n in (4096,32768) for k in (1,2,8,64,128,256) for s in ('burst','stride') if s=='stride' or k!=1]
    if which=='stress':return [(case(s,262144),4) for s in ('high','bounded','repeat')]
    if which=='capacity':return [(case('high',n),4) for n in (65533,65536,131069,131072,262141,262144)]
    if which=='main':return [(case(s,n),100) for n in (256,4096) for s in primary]
    if which=='core':return [(case(s,n),40) for n in (256,4096) for s in ['high','named','bounded','repeat','fold']]
    if which=='allocator':return [(case(s,n),25) for n in (256,4096,16384) for s in ['high','bounded','named']]
    if which=='scale':
        return [(case(s,n), 20 if n<=1024 else 6 if n<=8192 else 4) for s in ['high','bounded','independent','repeat','literal','fold','named'] for n in (16,32,64,128,256,512,1024,2048,4096,8192,16384,32768,100000) if n<=32768 or s in ('high','bounded','repeat','independent')]
    if which=='schedule':
        return [(k,12) for n in [4096,16384] for k in [
        case('continuous',n,s='high'),case('reopen',n,c=1,s='high'),
        case('chunk32',n,c=32,s='high'),case('blocks',n,c=256),
        case('serial',256,n//256,s='high'),case('interleave',256,n//256,32,'high'),
        case('interleave1',256,n//256,1,'high'),case('bounded',n),
        case('manybound',256,n//256,s='bounded')]]
    if which=='wide':return [(case(s,n),12 if n<4096 else 6) for n in [256,4096] for s in ['fp','cast','cmp','memory','gep','call','switch','aggregate','edit']]+[(case('cfg',n),6) for n in [64,512]]
    if which=='kernel':return [(case(s,n),24 if n<10000 else 4) for s in ['high','bounded','repeat'] for n in (256,4096,32768,100000)]
    if which=='kextra':return [(k,14) for n in (256,4096,32768) for k in (case('reopen',n,c=1,s='high'),case('literal',n),case('fold',n))]
    if which=='joint':return [(case(s,n),20 if n<=4096 else 4) for s in ['high','bounded','repeat','named','protected','dynamic','literal','fold'] for n in [256,4096,32768]]
    if which=='isolate':return [(case(s,n),30 if n<=4096 else 4) for s in ('high','bounded','independent','repeat') for n in (256,4096,32768)]
    if which=='edit':return [(case(s,n),10) for s in ('high','bounded','repeat','independent','named','literal','blocks') for n in (256,4096)]
    raise ValueError(which)
class Worker:
    def __init__(self,name,cpu,allocator):
        env=os.environ.copy()
        if name.startswith(('ix','ab')):
            prefix,suffix=name.split('-',1)
            env['LK_ABLATION']=prefix[2:]
            name=('fork-' if prefix.startswith('ab') else 'index-')+suffix
        if name.startswith('iw'):
            env['LK_ABLATION']='55'
        if allocator=='jemalloc':env['LD_PRELOAD']='/lib/x86_64-linux-gnu/libjemalloc.so.2'
        self.p=sp.Popen(['taskset','-c',str(cpu),W/name],env=env,stdin=sp.PIPE,stdout=sp.PIPE,text=True,bufsize=1)
    def run(self,s,n,g,c):
        self.p.stdin.write(f'{s} {n} {g} {c}\n')
        line=self.p.stdout.readline()
        vals=list(map(int,line.split()))
        assert len(vals)==17,(line,s,n,g,c,self.p.poll())
        return vals
    def close(self):
        self.p.stdin.close()
        assert self.p.wait()==0
def run(trial,profile,base,impl,allocator='system',sessions='6'):
    root=Path('data');root.mkdir(exist_ok=True)
    tag='-'.join((trial,profile,impl,allocator))
    path=root/(tag+'.csv.gz')
    print(tag,flush=True)
    cases=sets(trial)
    with gzip.open(path,'wt',compresslevel=7) as f:
        out=csv.writer(f,lineterminator='\n');out.writerow(COLS)
        for sess in range(int(sessions)):
            cpu=(1,3)[sess%2]
            if os.environ.get('SAMPLE_HOST'):
                def record(mark):
                    def read(path):
                        p=Path(path)
                        return p.read_text().strip() if p.exists() else ''
                    import json
                    with open(os.environ['SAMPLE_HOST'],'a') as log:
                        cpu_line=next((l for l in read('/proc/stat').splitlines() if l.startswith('cpu'+str(cpu)+' ')),'')
                        print(json.dumps([tag,sess,cpu,mark,time.monotonic(),read('/sys/fs/cgroup/cpu.stat'),read('/proc/pressure/cpu'),cpu_line]),file=log)
                record('start')
            rng=random.Random(74101+sess)
            procs={name:Worker(name,cpu,allocator) for name in (base,impl)}
            # Paired AB and BA, each case exactly balanced in every session.
            # Group bursts by size/case to avoid changing heap history on every request.
            batches=cases[:];rng.shuffle(batches)
            for (name,s,n,g,c),runs in batches:
                for p in procs.values():
                    for _ in range(6 if n*g<=4096 else 2):p.run(s,n,g,c)
                for k in range(runs):
                    if k%2==0:first=rng.randrange(2)
                    reverse=first^(k%2)
                    answer=[]
                    for side in ([1,0] if reverse else [0,1]):
                        method=(base,impl)[side]
                        vals=procs[method].run(s,n,g,c)
                        answer.append(vals[:2])
                        out.writerow([trial,profile,allocator,sess,cpu,k,reverse,side,method,name,s,n,g,c,*vals])
                    assert answer[0]==answer[1],(s,n,g,c,answer)
            for p in procs.values():p.close()
            if os.environ.get('SAMPLE_HOST'):record('end')
            f.flush()
            print('session',sess,cpu,round(time.monotonic(),1),flush=True)
if __name__=='__main__':run(*sys.argv[1:])
