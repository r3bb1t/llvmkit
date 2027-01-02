"""One additional downstream driver for the previous isolated narrow worker. No in-tree edits."""
from audit import *
from trials import run,more,measure
import json,time,resource
U=Path(os.environ['U'])
base=U/'narrow'
source=base/'crates/llvmkit-transforms/src/scalar'
def build(instrument=False):
    dce=(Path.cwd().parents[4]/'crates/llvmkit-transforms/src/scalar/dce.rs').read_text()
    i=dce.index('        let mut previously_seen')
    j=dce.index('        if !patch.erase',i)
    body=dce[:i]+"""
        use llvmkit_ir::{Classified,InstructionKind,AddKind,SubKind};
        let pair=if ROLES {
            match view.classify(){
                Classified::Inst(InstructionKind::Add(AddKind::Scalar(i)))=>Some([i.rhs().as_erased().resolve_global_reference().id(),i.lhs().as_erased().resolve_global_reference().id()]),
                Classified::Inst(InstructionKind::Sub(SubKind::Scalar(i)))=>Some([i.rhs().as_erased().resolve_global_reference().id(),i.lhs().as_erased().resolve_global_reference().id()]),
                _=>None,
            }
        }else{None};
        let mut stack=[None,None];
        let mut heap=Vec::new();
        if let Some([a,b])=pair {
            stack=[Some(a),(a!=b).then_some(b)];
        }else{
            let mut r=view.classify().operand_occurrences()?.rev()
                .map(|x|x.erased_operand().resolve_global_reference().id());
            let a=r.next();
            let b=r.next();
            if let Some(c)=r.next(){
                let mut unique=HashSet::new();
                heap.extend(a.into_iter().chain(b).chain([c]).chain(r).filter(|x|unique.insert(*x)));
            }else{
                stack=[a,b.filter(|x|Some(*x)!=a)];
            }
        }
"""+dce[j:].replace('operands.into_iter().rev()', 'stack.into_iter().flatten().rev().chain(heap.into_iter().rev())')
    body=body.replace('fn dce<B: ModuleBrand>','fn dce<B: ModuleBrand,const ROLES:bool>').replace('fn erase_dead<B: ModuleBrand>','fn erase_dead<B: ModuleBrand,const ROLES:bool>').replace('edit(erase_dead)','edit(erase_dead::<B,ROLES>)')
    (X/'stack.rs').write_text(body)
    simp=(source/'inst_simplify_pass.rs').read_text()
    simp=simp.replace('let mut scope = patch.worklist()?;', 'let mut last=None; let mut scope = patch.worklist()?;')
    simp=simp.replace('if !dominators.is_reachable_from_entry(parent) {', '''let reachable=match last{
            Some((b,v)) if parent==b=>v,
            _=>{let v=dominators.is_reachable_from_entry(parent); last=Some((parent,v));v}
            };
            if !reachable {''')
    (X/'local.rs').write_text(simp)
    driver=(U/'series.rs').read_text().replace('mod timer;','mod timer;mod stack;mod local;')
    driver=driver.replace('    let text = std::fs::read','''    let choice=task;
    let task=if matches!(choice,"stack"|"roles"|"cache"|"fused"){"static"}else{task};
    let text = std::fs::read''')
    before='(combined.run(m, &mut a)?, 0)'
    assert before in driver
    driver=driver.replace(before,'''{
        macro_rules! dispatch { ($s:expr,$d:expr)=>{module_pipeline((for_each_function(function_pipeline(($s,$d))),)).run(m, &mut a)?} }
        (match choice{
            "stack"=>dispatch!(InstSimplifyPass,stack::dce::<DynBrand,false>()),
            "roles"=>dispatch!(InstSimplifyPass,stack::dce::<DynBrand,true>()),
            "cache"=>dispatch!(local::InstSimplifyPass,dce::<DynBrand>()),
            "fused"=>dispatch!(local::InstSimplifyPass,stack::dce::<DynBrand,true>()),
            _=>combined.run(m,&mut a)?,
        },0)
    }''')
    f=X/'real.rs';f.write_text(driver)
    deps=P.parent/'cargo/native/deps'
    args=['rustc','--crate-name','repeatpass','--edition=2024','-Copt-level=3','-Clto=fat','-Ccodegen-units=1','-Ctarget-cpu=native','-L','dependency='+str(deps)]
    for lib in ['llvmkit_ir','llvmkit_transforms','llvmkit_asmparser','rustix']:
        def eligible(p):
            k=p.stem[3:]
            if lib=='rustix':
                return 'use-libc' not in json.loads((deps.parent/'.fingerprint'/k/'lib-rustix.json').read_text())['features']
            return str(base/'crates') in p.with_name(k+'.d').read_text()
        sel=max((q for q in deps.glob('lib'+lib+'-*.rlib') if eligible(q)),key=lambda a:a.stat().st_mtime)
        args+=['--extern',lib+'='+str(sel)]
    if instrument:
        alloc='#[global_allocator] static ALLOC:&stats_alloc::StatsAlloc<std::alloc::System>=&stats_alloc::INSTRUMENTED_SYSTEM;'
        f=X/'real_alloc.rs'
        driver=driver.replace("mod timer;", "mod timer;"+alloc)
        driver=driver.replace('let t3 = tick();','let t3 = tick(); let init=ALLOC.stats();')
        driver=driver.replace('let t4 = tick();','''let delta=ALLOC.stats()-init;let t4 = tick();
            eprintln!("{key} {n} {} {} {} {} {} {}", delta.allocations,delta.deallocations,delta.reallocations,delta.bytes_allocated,delta.bytes_deallocated,delta.bytes_reallocated);''')
        f.write_text(driver)
        args+=['--extern','stats_alloc='+str(X.parent/'libstats_alloc.rlib')]
    start=time.monotonic()
    target=X/('actual-alloc' if instrument else 'actual')
    sp.run([*args,f,'-o',target],check=True)
    print(time.monotonic()-start,resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,target.stat().st_size)
def instrument():
    build(True)
    for n in (16,64,512,1024):
        for mode in ('pipe','static','stack','roles','cache','fused','dce','simp','dompipe'):
            line=f'{mode}_many {n} 1 0\n'
            out=sp.run([X/'actual-alloc'],input=line,capture_output=True,text=True,check=True)
            plain=sp.check_output([X/'actual'],input=line,text=True)
            assert plain.split()[:3]==out.stdout.split()[:3]
            print(out.stderr.strip(),flush=True)
def check():
    for k in ('many','edge','shared'):
        for n in (16,64,512):
            expected=execute(P/f'inputs/{k}{n}.ll')
            result=None
            for w,mode in [('ref-core','static'),('narrow','static')]+[('actual',m) for m in ['static','cache','roles','stack','fused']]:
                f,h,trace=emit(w,mode+'_'+k,n)
                v,e=verify(f)
                assert e==expected
                stats=(v,e,h)
                if result is None:result=stats
                assert result==stats,(w,mode,k,n,h)
                if w=='narrow':old=trace
                if w=='actual':assert trace==old
            print(k,n,h,e,hashlib.sha256(v.encode()).hexdigest()[:16],old.splitlines()[-1],flush=True)
def timeall():
    class Original(run.Worker):
        def call(self,key,n,r):
            if self.name!='actual':key='static_'+key.split('_',1)[1]
            return super().call(key,n,r)
    run.Worker=Original
    if not (X/'act-left').exists():(X/'act-left').symlink_to(X/'actual')
    cases=[]
    more('stack_many roles_many cache_many fused_many',[16,64,512],1,6,to=cases)
    more('fused_edge fused_shared',[64],1,6,to=cases)
    measure('intervene','act-left','actual',cases)
    measure('oldnew','ref-core','actual',[c for c in cases if c[0].startswith('fused')])
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
