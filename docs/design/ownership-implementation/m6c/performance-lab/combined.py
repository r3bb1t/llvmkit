"""Replay actual external tests and the example on the indexed copy."""
from compile import *
from validate import check
import hashlib
env=dict(os.environ,LK_ABLATION='55')
tests='typed_edit_surface ssa_publication derived_struct_schema builder_typed_call address_space_pointers instruction_typed_operands function_declaration_authority semantic_integer_instructions builder_typed_memory ssa_builder block_call_typed'.split()
if sys.argv[1]=='tests':
    for name in tests:
        path=repo/f'crates/llvmkit-ir/tests/{name}.rs'
        args=['--test','-Copt-level=0']
        if name=='ssa_builder':
            prop,=(W/'gtest/release/deps').glob('libproptest-*.rlib')
            args+=['-L','dependency='+str(prop.parent),'--extern','proptest='+str(prop)]
        build('it-'+name,path.read_text(),fork='index',extra=args)
        sp.run([W/('it-'+name),'--test-threads=1'],env=env,check=True)
    for k in ['7','23','39','55']:
        os.environ['LK_ABLATION']=k
        print('policy',k,flush=True)
        check('rust-native','index-native','isolate')
    check('llvm-native','index-native','schedule')
    check('llvm-native','index-native','joint')
if sys.argv[1]=='lift':
    actual=(repo/'crates/llvmkit-ir/examples/lifter_session/src/main.rs').read_text()
    src=actual[:actual.index('pub fn main()')]+'''
mod timer;
use timer::{tick,Trace,serve};
fn timed(out:Option<&str>)->Result<Trace,IrError>{
 let t0=tick();
 let mut session=LifterSession::new(Module::branded::<Cpu,_>("lifted")?,PROGRAM)?;
 let t1=tick();
 let count=drive(&mut session,false)?;
 let t2=tick();
 let verified=session.finish()?;
 let t3=tick();
 let uses=verified.instruction_count();
 let t4=tick();
 let t5=tick();
 let text=std::hint::black_box(verified.to_string());
 let bytes=text.len();
 let t6=tick();
 if let Some(path)=out{std::fs::write(path,&text).unwrap()}
 drop(text);drop(verified);
 let t7=tick();
 Ok(Trace{phases:[t0,t1,t2,t3,t4,t5,t6,t7],count,uses,bytes})
}
fn main(){serve(|_,_,_,_,out|timed(out).unwrap())}
'''
    for name,fork in [('lift',False),('iwlift','index')]:
        build(name,src,fork=fork)
        path=W/'sample.ll'
        result=sp.check_output([W/name,path],input='lift 1 1 1\n'*2,env=env,text=True)
        assert path.read_text()==Path('../consumer-review/evidence/lifted.ll').read_text()
        print(name,result,hashlib.sha256(path.read_bytes()).hexdigest())
