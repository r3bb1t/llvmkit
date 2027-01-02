"""Paired clocks. No censoring. Keep rejected cases outside equivalence estimates."""
from pathlib import Path
import subprocess as sp,os,random,sys,gzip,json,time
P=Path(os.environ['P'])
base=[]
def more(text,ns,reps=1,k=10,to=base):
    to.extend((x,n,reps,k) for x in text.split() for n in ns)
more('dom_chain dom_back',[16,128],2,10)
more('dom_chain',[512],1,2)
more('dom_dense',[32],2,6)
more('dom_diamond tree_diamond cfg_diamond reach_diamond blocks_diamond phi_diamond',[32],3,8)
more('dom_nest',[128],2,8)
more('dom_add',[1024],2,8)
more('scan_add class_add roles_add fixed_add users_add resolve_add',[512],24,12)
more('cold_chain',[32],1,16)
more('warm_chain keep_chain',[32],1000,20)
more('expire_chain',[32],12,10)
more('mssa_mem vermem_mem',[64],1,12)
more('hotmem_mem',[64],512,10)
more('expmem_mem',[16],8,10)
more('alias_alloc',[32],1,12)
more('known_bits demand_bits',[256],1,12)
more('dce_dead dce_star simp_prop pipe_prop pipe_fan pipe_clean dompipe_clean static_clean',[128],1,12)
more('pipe_mem dompipe_diamond',[32],1,8)
more('pipe_rust',[1],1,18)
more('module_many noop_many instrument_many typed_many long_many nest_many',[32],1,10)
more('pipe_many static_many',[16],1,10)
more('noop_add module_add',[1],1,36)
extra=[]
more('dom_chain',[4,32,64,256,1024],1,2,to=extra)
more('dce_star dce_dead scan_add roles_add fixed_add',[32,256,1024,4096],1,4,to=extra)
more('pipe_clean pipe_fan pipe_prop',[16,512],1,4,to=extra)
more('long_many pipe_many noop_many',[4,128],1,4,to=extra)
more('dompipe_diamond cfg_diamond',[8,64],1,6,to=extra)
focus=[]
more('dom_chain dom_back',[128,512],1,4,to=focus)
more('dom_dense',[32],2,8,to=focus)
more('tree_diamond dompipe_diamond dom_diamond',[64],1,6,to=focus)
more('dce_dead dce_star',[128,1024],1,10,to=focus)
more('pipe_many pipe_clean',[64],1,10,to=focus)
more('static_clean static_many',[64],1,10,to=focus)
more('pipe_rust',[1],1,18,to=focus)
watch=[]
more('dom_chain dce_dead pipe_clean',[128],1,30,to=watch)
more('known_bits',[128],1,22,to=watch)
more('warm_chain',[32],1024,32,to=watch)
more('noop_many',[32],1,24,to=watch)
huge=[]
more('dom_chain',[2048,8192,16384],1,2,to=huge)
more('scan_add fixed_add',[16384,65536],2,2,to=huge)
more('dce_dead',[4096],1,2,to=huge)
more('pipe_many',[512],1,2,to=huge)
def plan():
 return {
 'release':('ref-release','kit-release',base),
 'native':('ref-native','kit-native',base),
 'scale':('ref-native','kit-native',extra),
 'train':('kit-release','all-release',focus),
 'integrated':('kit-native','all-native',focus),
 'reference':('ref-native','all-native',focus),
 'rebuild':('ref-core','kit-native',watch),
 'deep':('ref-native','all-native',huge)}
class Worker:
 def __init__(self,name,cpu):
    self.name=name
    self.p=sp.Popen(['taskset','-c',str(cpu),P/name],stdin=sp.PIPE,stdout=sp.PIPE,text=True,bufsize=1)
 def call(self,key,n,r):
    self.p.stdin.write(f'{key} {n} {r} 0\n')
    s=self.p.stdout.readline().strip()
    values=list(map(int,s.split()))
    if len(values)!=17:raise RuntimeError(self.name,key,n,s,self.p.poll())
    return values
 def close(self):
    self.p.stdin.close()
    assert self.p.wait()==0
def host(cpu):
 return [time.monotonic(),list(map(int,Path('/proc/stat').read_text().splitlines()[1+cpu].split()[1:9])),Path('/sys/fs/cgroup/cpu.stat').read_text()]
def measure(name,left,right,cases):
 print(name,len(cases),flush=True)
 with gzip.open('data/'+name+'.gz','wt',compresslevel=8) as log:
    for s in range(6):
        cpu=[1,3][s%2]
        start=host(cpu)
        workers=[Worker(w,cpu) for w in [left,right]]
        rng=random.Random(434+s)
        batch=cases[:];rng.shuffle(batch)
        for key,n,r,k in batch:
            for w in workers:
                for _ in range(2 if k<=4 else 5):w.call(key,n,r)
            for i in range(k):
                if i%2==0:first=rng.randrange(2)
                order=first^(i%2)
                a=[w.call(key,n,r) for w in workers[::1-2*order]][::1-2*order]
                fields=1 if left=="change" else 2
                assert a[0][:fields]==a[1][:fields],(name,key,n,a)
                print(json.dumps([s,cpu,key,n,r,i,order,*a],separators=(',',':')),file=log)
        for w in workers:w.close()
        log.flush()
        with open('data/'+name+'.host','a' if s else 'w') as f:print(json.dumps([s,cpu,left,right,start,host(cpu)]),file=f)
        print(name,s,round(time.monotonic()-start[0],1),flush=True)
def screen(workers):
    for case in base+extra+focus:
        key,n,r,k=case
        answers=[w.call(key,n,r) for w in workers]
        print(key,n,*(f'{a[0]}:{a[1]}' for a in answers),len({tuple(a[:2]) for a in answers})==1,flush=True)
    for w in workers:w.close()
if __name__=='__main__':
 for name in sys.argv[1:]:
    if name=='screen':screen([Worker(v,1) for v in ['ref-release','kit-release','all-release']])
    else:measure(name,*plan()[name])
