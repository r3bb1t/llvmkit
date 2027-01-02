from compile import *
from pulse import memory,compile_probes
from validate import check
from measure import run
import hashlib
def save_mem():
    compile_probes(True)
    for name in ('dense','pages','split'):
        src=Path('compact.rs').read_text()
        src=src.replace('let t1 = tick();','let region=stats_alloc::Region::new(GLOBAL); stop(); let t1=tick();')
        for k in (2,5,7):src=src.replace(f'let t{k} = tick();',f'stop(); let t{k} = tick();')
        src=src.replace('stop(); let t2','let delta=region.change(); stop(); let t2')
        src=src.replace('stop(); let t7','''stop(); println!("{} 1 {} {} {} {} {} {}",n,delta.allocations,delta.deallocations,delta.reallocations,delta.bytes_allocated,delta.bytes_deallocated,delta.bytes_reallocated); let t7''')
        src+='''
#[global_allocator]
static GLOBAL:&stats_alloc::StatsAlloc<std::alloc::System>=&stats_alloc::INSTRUMENTED_SYSTEM;
fn stop(){
 use std::io::Read;
 println!("sync");
 std::fs::File::open("/dev/stdin").unwrap().read_exact(&mut [0]).unwrap()
}'''
        flags=[] if name=='dense' else ['--cfg',name]
        build('mem'+name,src,ir=False,extra=flags+['--extern','stats_alloc='+str(W/'libstats_alloc.rlib')])
    with open('evidence/extra-memory.jsonl','w') as f:
        for i in range(3):
            for s in ['high','bounded','fold']:
                for n in (4096,32768,100000):
                    for exe in ['pulse55','memdense','mempages','memsplit']:
                        print(json.dumps(memory(exe,s,n)),file=f,flush=True)
def build_stride():
    rust=Path('src/main.rs').read_text().replace('    let t0 = tick();','''let (kind,k)=shape.split_at(if shape.starts_with("stride"){6}else{5});
    let k= k.parse::<usize>().unwrap();
    let t0=tick();''')
    rust=rust.replace('            match shape {','''            match kind {
            "stride"|"burst"=>{
                let mut prev=*v;
                for i in start..end{
                    let high=if kind=="burst"{ i<n/k }else{i%k==0};
                    let next=b.int_add(if high{*x}else{prev},*v,"")?;
                    prev=*v;*v=next;
                }
            },''')
    for exe,fork in [('sprod',False),('iwstride','index')]:build(exe,rust,'native',fork=fork)
    cpp=Path('llvm.cpp').read_text().replace('    t[0]=tick();','''    bool burst=s.starts_with("burst");
    U step=std::stoul(s.substr(burst?5:6));
    t[0]=tick();''').replace('s.starts_with("burst")','s.rfind("burst",0)==0')
    cpp=cpp[:cpp.index('                if(s=="high"')]+'''
                Value *prev=p.v;
                for(U k=i;k<end;++k){
                    bool high=burst?k<n/step:k%step==0;
                    Value *next=b.CreateAdd(high?p.x:prev,p.v);
                    prev=p.v;p.v=next;
                }
'''+cpp[cpp.index('            }\n        }\n        t[2]'):]
    (W/'stride.cpp').write_text(cpp)
    sp.run(['bash',here/'cpp.sh','native','stride'],cwd=W,check=True)
    path=W/'pattern.ll'
    for (_,s,n,_,_),_ in sets('stride'):
        k=int(s[5:] if s.startswith('burst') else s[6:])
        bodies=[]
        for exe in ('stride-native','sprod','iwstride'):
            row=sp.check_output([W/exe,path],input=f'{s} {n} 1 {n}\n',text=True,env=dict(os.environ,LK_ABLATION='55'))
            assert list(map(int,row.split()[:2]))==[n+1,n//k]
            raw=path.read_text()
            bodies.append(raw[raw.index('define '):].strip())
        assert bodies[0]==bodies[1]==bodies[2]
        sp.run(['opt-22','-passes=verify','-disable-output',path],check=True)
        if n==4096:
            prev=v=7
            for i in range(n):
                high=(i<n//k if s.startswith('burst') else i%k==0)
                prev,v=v,(v+(3 if high else prev))%(1<<64)
            stub=f'\ndefine i32 @main(){{\n%r=call i64 @f0(i64 3,i64 7)\n%bad=icmp ne i64 %r,{v}\n%v=zext i1 %bad to i32\nret i32 %v\n}}'
            sp.run(['lli-22','-'],input=raw+stub,text=True,check=True)
        print(s,n,n//k,hashlib.sha256(bodies[0].encode()).hexdigest()[:16],flush=True)
    check('llvm-native','dense-native','stress')
    os.environ['LK_ABLATION']='55'
    check('llvm-native','index-native','stress')
def timing():
    os.environ["SAMPLE_HOST"]='evidence/stress-placement.jsonl'
    assert not Path(os.environ["SAMPLE_HOST"]).exists()
    run('stride','native','sprod','iwstride')
    run('stride','native','stride-native','sprod')
    run('stress','native','llvm-native','dense-native')
    run('stress','native','llvm-native','ix55-native')
if __name__=='__main__':globals()[sys.argv[1]]()
