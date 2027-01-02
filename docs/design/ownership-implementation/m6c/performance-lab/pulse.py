"""Instrumented growth, allocator and resident diagnostics. Never pool these with paired timing."""
from compile import *
import gzip,statistics as st
sys.path.insert(0,str(here.parent/'consumer-review'))
from costs import probe
def compile_probes(advanced=False):
    alloc=probe(W)
    for fork in (['index'] if advanced else [False,True]):
        src=Path('src/main.rs').read_text().replace('    let t0 = tick();','''
    let mut log=Vec::with_capacity(n/chunk+1);
    let measure=std::env::var_os("STOP").is_some();
    let t0 = tick();''').replace('    let t1 = tick();','''
    let region=stats_alloc::Region::new(GLOBAL);
    if measure{stop()}
    let t1 = tick();''').replace('        for (f, place,','''
        let before=std::time::Instant::now();
        for (f, place,''').replace('    }\n    let t2','''
        log.push((end,before.elapsed().as_nanos(),region.change()));
    }
    if measure{stop()}
    let t2''').replace('    let t5','    if measure{stop()}\n    let t5').replace('    let t7','''
    if measure{stop()}
    for (end,dt,x) in log{
        println!("{} {} {} {} {} {} {} {}",end,dt,x.allocations,x.deallocations,x.reallocations,x.bytes_allocated,x.bytes_deallocated,x.bytes_reallocated)
    }
    let t7''')
        src+='''
#[global_allocator]
static GLOBAL:&stats_alloc::StatsAlloc<std::alloc::System>=&stats_alloc::INSTRUMENTED_SYSTEM;
fn stop(){
 use std::io::Read;
 println!("sync");
 std::fs::File::open("/dev/stdin").unwrap().read_exact(&mut [0]).unwrap()
}'''
        build('pulse55' if advanced else 'pulse'+str(int(fork)),src,fork=fork,extra=['--extern','stats_alloc='+str(alloc)])
    if advanced:return
    cpp=Path('llvm.cpp').read_text().replace('void bench','void stop(){int ack;std::cout<<"sync"<<std::endl;std::cin>>ack;}\nvoid bench')
    for k in (1,2,5,7):cpp=cpp.replace(f't[{k}]=tick();',f'stop();t[{k}]=tick();')
    (W/'pulse.cpp').write_text(cpp)
    sp.run(['bash',here/'cpp.sh','release','pulse'],cwd=W,check=True)
def memory(exe,s,n):
    p=sp.Popen(['taskset','-c','1',W/exe],stdin=sp.PIPE,stdout=sp.PIPE,text=True,bufsize=1,env=dict(os.environ,STOP='1',LK_ABLATION='55' if exe=='pulse55' else '7'))
    p.stdin.write(f'{s} {n} 1 {n}\n')
    rows=[]
    for _ in range(4):
        assert p.stdout.readline().strip()=='sync'
        read=lambda f:Path(f'/proc/{p.pid}/{f}').read_text()
        fields={v.split(':')[0]:v.split(':')[1].strip().split()[0] for v in (read('smaps_rollup')+read('status')).splitlines() if ':' in v and v.split(':')[1].strip()}
        rows.append([int(fields[k]) for k in ('Rss','Private_Dirty','VmHWM')])
        p.stdin.write('1\n' if exe.endswith('release') else '1');p.stdin.flush()
    rest=p.communicate(timeout=30)[0].splitlines()
    assert p.returncode==0
    return [exe,s,n,rows,rest[:-1]]
def collect():
    with open('evidence/memory.jsonl','w') as f:
        for i in range(3):
            for s in ['high','bounded','independent','named','fold']:
                for n in (4096,32768,100000):
                    for exe in ['pulse-release','pulse0','pulse1']:
                        print(json.dumps(memory(exe,s,n)),file=f,flush=True)
    with gzip.open('data/marginal.txt.gz','wt') as f:
        for i in range(8):
            for s in ('high','bounded','independent','repeat'):
                for chunk,n in ((1,160),(128,131072)):
                    for exe in ('pulse0','pulse1'):
                        raw=sp.check_output(['taskset','-c',str(1+2*(i%2)),W/exe],input=f'{s} {n} 1 {chunk}\n',text=True,env=dict(os.environ,LK_ABLATION='7'))
                        lines=raw.splitlines()[:-1]
                        assert len(lines)==n//chunk
                        for row in lines:print(i,s,chunk,exe,row,file=f)
if __name__=='__main__':globals()[sys.argv[1]]()
