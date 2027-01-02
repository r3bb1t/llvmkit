"""Additional probes, never treated as equivalent release timings."""
from run import *
W=P.parent
R=Path.cwd().parents[4]
def dep(name,kind):
    libs=[]
    for f in (W/'cargo/release/deps').glob('lib'+name+'-*.rlib'):
        target=f.stem[3:]
        if name=='rustix':
            features=json.load(open(W/'cargo/release/.fingerprint'/target/'lib-rustix.json'))['features']
            if 'use-libc' in features:continue
        elif str((R if kind=='kit' else P/kind)/'crates'/name.replace('_','-')/'src/lib.rs') not in f.with_name(target+'.d').read_text(): continue
        libs.append(f)
    if name in ("llvmkit_ir","rustix"):return max(libs,key=lambda f:f.stat().st_mtime)
    assert len(libs)==1,libs
    return libs[0]
def compile_probe(kind,src,dest):
    file=P/(dest+'.rs')
    file.write_text(src.replace('../performance-lab/src/timer.rs',str(Path('../performance-lab/src/timer.rs').resolve())))
    args=['rustc','--crate-name','diagnostic','--edition=2024','-Copt-level=1','-L','dependency='+str(W/'cargo/release/deps')]
    for lib in ['llvmkit_ir','llvmkit_transforms','llvmkit_asmparser','rustix']:
        args+=['--extern',lib+'='+str(dep(lib,kind))]
    sp.run([*args,'--extern','stats_alloc='+str(W/'libstats_alloc.rlib'),file,'-o',P/dest],check=True)
def build():
    s=Path('bench.rs').read_text()
    s=s.replace('let t3 = tick();','stop();let area=stats_alloc::Region::new(GLOBAL);let t3=tick();')
    s=s.replace('let t4 = tick();','let t4=tick();let x=area.change();stop();')
    s=s.replace('let t7 = tick();','''stop();println!("{} {} {} {} {} {}",x.allocations,x.deallocations,x.reallocations,x.bytes_allocated,x.bytes_deallocated,x.bytes_reallocated);let t7=tick();''')
    s+="""
#[global_allocator]
static GLOBAL:&stats_alloc::StatsAlloc<std::alloc::System>=&stats_alloc::INSTRUMENTED_SYSTEM;
fn stop(){
 use std::io::Read;
 println!("sync");
 std::fs::File::open("/dev/stdin").unwrap().read_exact(&mut [0]).unwrap()
}"""
    for kind in ['kit','all']:compile_probe(kind,s,kind+'-diag')
def cpp():
    cpp=Path('ref.cpp').read_text().replace('Tick tick()', 'void pause_test(){if(getenv("PAUSES")){int ack;cout<<"sync"<<endl;cin>>ack;}} __attribute__((noinline)) Tick tick()')
    for n in [3,4,7]:cpp=cpp.replace(f't[{n}]=tick();',f'pause_test();t[{n}]=tick();')
    (P/'diag.cpp').write_text(cpp)
    script=Path('ref.sh').read_text().replace(' ref.cpp',' "$P/diag.cpp"').replace('ref-$mode','ref-diag')
    sp.run(['bash','-c',script,'_','release'],check=True)
def mem(tasks=None):
 for case,n,r in tasks or [('cold_chain',1024,1),('dom_chain',512,1),('mssa_mem',512,1),('roles_add',4096,4),('fixed_add',4096,4),('warm_chain',64,512),('dce_dead',4096,1),('pipe_many',256,1),('pipe_fan',512,1),('dompipe_diamond',128,1),('instrument_many',256,1),('demand_bits',1024,1)]:
  for kind in ['kit','all','ref']:
   for _ in range(3):
    p=sp.Popen([P/(kind+'-diag')],stdin=sp.PIPE,stdout=sp.PIPE,text=True,bufsize=1,env=dict(os.environ,PAUSES='1'))
    p.stdin.write(f'{case} {n} {r} 0\n')
    rows=[]
    for step in range(3):
        assert p.stdout.readline().strip()=='sync'
        read=lambda f:Path(f'/proc/{p.pid}/{f}').read_text()
        fields={v.split(':')[0]:v.split(':')[1].strip().split()[0] for v in (read('status')+read('smaps_rollup')).splitlines() if ':' in v and v.split(':')[1].strip()}
        rows.append([int(fields[k]) for k in ['Private_Dirty','VmRSS','VmHWM']])
        p.stdin.write('1\n' if kind=='ref' else '1');p.stdin.flush()
    area=[] if kind=='ref' else list(map(int,p.stdout.readline().split()))
    assert len(p.stdout.readline().split())==17
    p.stdin.close();assert p.wait()==0
    print(json.dumps([kind,case,n,r,area,rows]),flush=True)
def counters(tasks=None):
 env=dict(os.environ,VALGRIND_LIB=str(W/'diag/usr/libexec/valgrind'))
 for key,n,r in tasks or [('dom_chain',128,1),('dce_dead',128,1),('warm_chain',16,512),('roles_add',256,3),('fixed_add',256,3),('noop_many',32,1),('pipe_clean',64,1),('mssa_mem',32,1)]:
    for worker in ['kit-val','all-val','ref-diag']:
        p=P/('second' if tasks else 'call')
        name='tick*' if worker=='ref-diag' else '*timer::tick*'
        flags=['--tool=callgrind','--dump-before='+name,'--callgrind-out-file='+str(p),'--cache-sim=yes','--branch-sim=yes','--D1=32768,8,64','--I1=32768,8,64','--LL=33554432,16,64']
        for f in P.glob(p.name+'.[0-9]*'):f.unlink()
        sp.run([W/'diag/usr/bin/valgrind',*flags,P/worker],input=f'{key} {n} {r} 0\n',text=True,env=env,check=True,stdout=sp.DEVNULL)
        if tasks:
            a=sp.check_output([W/'diag/usr/bin/callgrind_annotate','--auto=no','--show=Ir',str(p)+'.5'],text=True,errors='replace')
            rows=[l[:260] for l in a.splitlines() if '%' in l and 'PROGRAM TOTALS' not in l][:12]
            print(worker,key,n,*rows,file=sys.stderr,sep='\n')
        lines=Path(str(p)+'.5').read_text().splitlines()
        events=next(l for l in lines if l.startswith('events:')).split()[1:]
        vals=next(l for l in lines if l.startswith('summary:')).split()[1:]
        print(json.dumps([worker,key,n,r,dict(zip(events,map(int,vals)))]),flush=True)
def extra():
    mem([(k,256,1) for k in ['demand_masked','known_masked','alias_alloc']])
def trace():
    counters([(k,64,1)for k in ['demand_masked','known_masked','alias_alloc','pipe_many']])
if __name__=='__main__':
 for name in sys.argv[1:]:globals()[name]()
