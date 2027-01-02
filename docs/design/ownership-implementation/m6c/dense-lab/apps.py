from consumers import *
def loops():
    return lift().replace(' let program=if s=="step"',"""
 if s=="loop"{
   let end=0x1000+4*(n as u64-1);
   ops[0].1=Pseudo::MovI{dst:0,imm:0};
   ops[1].1=Pseudo::MovI{dst:1,imm:5};
   ops[2].1=Pseudo::BrZero{src:1,target:end};
   ops[n-3].1=Pseudo::SubI{dst:1,src:1,imm:1};
   ops[n-2].1=Pseudo::Jmp{target:0x1008};
 }
 let program=if s=="step" """)
def analysis():
    src=(repo/'crates/llvmkit-ir/tests/analysis_basic.rs').read_text()
    src=src[:src.index('#[derive',src.index('fn invalidate'))]
    return src+"""
mod timer;
use timer::{Trace,tick,serve};
fn benchmark(s:&str,n:usize)->IrResult<Trace>{
    let t0=tick();
    let mut m=llvmkit_ir::module_new!("perf")?;
    let mut k=m.layout_token();
    let ir=k.module();
    let f=k.globals().add_typed_function::<i64,(i64,i64),_>("f",Linkage::External)?;
    let f=ir.resolve(f)?;
    let bb=f.append_basic_block(&mut k,"entry")?;
    let (x,y)=f.params();
    let mut v=y.id();
    let b=f.builder(&mut k).position_at_end(bb)?;
    for _ in 0..n{v=b.int_add(x,v,"")?;}
    b.ret(v)?;
    let m=m.verify()?;
    let f=m.resolve(m.function_dyn("f").unwrap())?;
    let runs=Rc::new(Cell::new(0));
    let mut fam=FunctionAnalysisManager::new();
    fam.register_pass(CountFunctionAnalysis{runs:runs.clone()});
    let t1=tick();
    for _ in 0..n{
        let r=fam.result::<CountFunctionAnalysis,_>(m.analysis_read(),f)?;
        assert_eq!(std::hint::black_box(r.instructions),n+1);
        if s=="invalidate"{fam.invalidate(f,&PreservedAnalyses::none())?}
        if s=="preserve"{fam.invalidate(f,&PreservedAnalyses::all())?}
    }
    let t2=tick();
    assert_eq!(runs.get()as usize,if s=="invalidate"{n}else{1});
    let t3=tick();
    let count=m.instruction_count();
    let uses=runs.get()as usize;
    let t4=tick();
    drop(fam);let t5=tick();
    let text=m.to_string();let bytes=std::hint::black_box(text.len());let t6=tick();
    drop(text);drop(m);let t7=tick();
    Ok(Trace{phases:[t0,t1,t2,t3,t4,t5,t6,t7],count,uses,bytes})
}
fn main(){serve(|s,n,_,_,_|benchmark(s,n).unwrap())}
"""
if __name__=='__main__':
    for action in sys.argv[1:]:
        for tag,fork in [('base',False),('tile','tile')]:
            build(tag+action,globals()[action](),fork=fork)
