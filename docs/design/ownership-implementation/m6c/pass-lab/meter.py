"""Count actual verifier calls in a fresh copy. No skipped visits or forged evidence."""
from run import *
import shutil
def prepare():
    root=Path.cwd().parents[4];dst=P/'meter'
    dst.mkdir(exist_ok=False)
    for f in ['Cargo.toml','Cargo.lock']:shutil.copy2(root/f,dst/f)
    for f in ['crates','llvmkit']:shutil.copytree(root/f,dst/f,ignore=shutil.ignore_patterns('target','.git'))
    src=dst/'crates/llvmkit-ir/src'
    def replace(name,a,b):
        p=src/(name+'.rs')
        s=p.read_text()
        assert s.count(a)==1,a
        p.write_text(s.replace(a,b))
    with open(src/'lib.rs','a')as f:f.write("""
static EVENTS: [std::sync::atomic::AtomicU64;5]=[const{std::sync::atomic::AtomicU64::new(0)};5];
fn event(i:usize,n:u64){EVENTS[i].fetch_add(n,std::sync::atomic::Ordering::Relaxed);}
#[doc(hidden)]
pub fn probe_events()->[u64;5]{std::array::from_fn(|i|EVENTS[i].swap(0,std::sync::atomic::Ordering::Relaxed))}
""")
    replace('verifier','Verifier::<DynBrand>::new(ModuleView::new(module)).run()',"""
        let start=std::time::Instant::now();
        let r=Verifier::<DynBrand>::new(ModuleView::new(module)).run();
        crate::event(0,1);crate::event(1,start.elapsed().as_nanos() as u64);
        r""")
    replace('verifier','self.visit_function(f)?;','crate::event(2,1);self.visit_function(f)?;')
    replace('dominators','let cfg = FunctionCfg::from_admitted(function);','crate::event(3,1);let cfg = FunctionCfg::from_admitted(function);')
    replace('dominators','self.instructions = compute_instruction_maps(function.as_function());','crate::event(4,1);self.instructions = compute_instruction_maps(function.as_function());')
    with open(src/'instruction.rs','a')as f:f.write("""
impl<B:crate::ModuleBrand> crate::Module<B,crate::Verified>{
    #[doc(hidden)]
    pub fn closed_walk(&self,task:&str,reps:usize)->usize{
        let mut n=0;
        for f in self.functions(){
            let func=f.as_function();
            for _ in 0..reps{
                crate::basic_block::visit_stored_instruction_slots(func,|slot|{
                    let i=InstructionView::<B,crate::ReadOnly>::from_parts(slot,func.module);
                    if task=="scan"{std::hint::black_box(i.opcode());n+=1;}
                    else if task=="class"{std::hint::black_box(i.classify());n+=1;}
                    else{
                        i.data().kind.visit_operand_cells(
                          |block|BlockId::<Dyn,B>::from_raw(func.module.id(),block),
                          |cell,role|{std::hint::black_box((cell.slot(),role));n+=1;}
                        );
                    }
                })
            }
        }
        n
    }
}
""")
    # Keep counters off the reader kernel. Counters live only at verifier and DT entry.
    path=dst/Path.cwd().relative_to(root)
    path.mkdir(parents=True)
    (path.parent/'performance-lab/src').mkdir(parents=True)
    shutil.copy2('../performance-lab/src/timer.rs',path.parent/'performance-lab/src/timer.rs')
    for f in ['Cargo.toml','Cargo.lock']:shutil.copy2(f,path/f)
    driver=Path('bench.rs').read_text().replace('let t3 = tick();','probe_events();let t3=tick();').replace('let t4 = tick();','let t4=tick();let counts=probe_events();if out.is_some(){eprintln!("{counts:?}")}')
    driver=driver.replace('let mut sum = 0usize;',"""
        if matches!(task,"scan"|"class"|"roles"){return Ok(m.closed_walk(task,reps))}
        if task=="warm"{
            let mut count=0;
            for f in m.functions(){
                let tree=fam.result::<DominatorTreeAnalysis,_>(m.analysis_read(),f)?;
                for _ in 0..reps{sink(tree);count+=1;}
            }
            return Ok(count)
        }
        let mut sum = 0usize;""")
    (path/'bench.rs').write_text(driver)
def build():
    dest=P/'meter'/Path.cwd().relative_to(Path.cwd().parents[4])
    sp.run(['cargo','build','--locked','--release','-j2'],cwd=dest,check=True)
    shutil.copy2(P.parent/'cargo/release/passlab',P/'meter-release')
def audit():
    for key in ['noop_many','long_many','pipe_many','static_many','dompipe_clean','dce_dead','pipe_rust','dompipe_diamond','alias_alloc']:
        for n in ([1] if key=='pipe_rust' else [4,16,64]):
            for i in range(3):
                p=sp.run([P/'meter-release',P/'meter.ll'],input=f'{key} {n} 1 0\n',text=True,capture_output=True,check=True)
                ns=int(p.stdout.split()[9])
                print(json.dumps([key,n,ns,*json.loads(p.stderr)]))
def timing():
    cases=[]
    more('roles_add class_add scan_add',[256,4096],16,16,to=cases)
    more('warm_chain',[32],1024,24,to=cases)
    for tag,exe in [('borrow','kit-release'),('lower','ref-release')]:measure(tag,exe,'meter-release',cases)
if __name__=='__main__':
 for name in sys.argv[1:]:globals()[name]()
