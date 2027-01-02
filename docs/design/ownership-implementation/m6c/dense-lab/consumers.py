from make import *
import compile as compiler
dep0=compiler.dep
def select(name,mode='release',fork=False):
    if name!='llvmkit_ir' or fork not in ('range','tile','visit'):return dep0(name,mode,fork)
    paths=[p for p in (W/'cargo'/mode/'deps').glob('libllvmkit_ir-*.rlib') if str(N/fork/'index/crates/llvmkit-ir/src/lib.rs') in p.with_name(p.stem[3:]+'.d').read_text()]
    assert len(paths)==1,paths
    return paths[0]
compiler.dep=select
os.environ['LK_ABLATION']='55'
def lift():
    actual=(repo/'crates/llvmkit-ir/examples/lifter_session/src/main.rs').read_text()
    src=actual[:actual.index('pub fn main()')]+(here/'combined.py').read_text().split("'''")[1]
    src=src.replace('fn timed(out:', 'fn timed(s:&str,n:usize,out:').replace('|_,_,_,_,out|timed(out)','|s,n,_,_,out|timed(s,n,out)')
    return src.replace(' let t0=tick();','''
 let mut ops=Vec::new();
 if s!="step"{
    for i in 0..n{
       let op=if i<2{Pseudo::MovI{dst:i,imm:i as i32+1}}
       else if i+1==n{Pseudo::Ret{src:0}}
       else if s=="alternate" && i%4==0{Pseudo::SubI{dst:0,src:0,imm:1}}
       else{Pseudo::Add{dst:0,lhs:0,rhs:1}};
       ops.push((0x1000+i as u64*4,op))
    }
 }
 let program=if s=="step"{PROGRAM}else{&ops};
 let t0=tick();''').replace('?,PROGRAM)?','?,program)?')
def scan():
    return (W/'scan.rs').read_text().replace('for occurrence in i.classify().operand_occurrences()?{black_box(occurrence.role());seen+=1;}','''
              match i.classify(){
                Classified::Inst(InstructionKind::Add(ScalarOrVector::Scalar(add)))=>{
                   let pair=add.operands();
                   black_box((OperandRole::<()>::Left,pair.lhs()));
                   black_box((OperandRole::<()>::Right,pair.rhs()));seen+=2;
                }
                other=>for occurrence in other.operand_occurrences()?{black_box(occurrence.role());seen+=1;}
              }''')
if __name__=='__main__':
    for cmd in sys.argv[1:]:
        if cmd=='visit':
            src=(W/'scan.rs').read_text().replace('for occurrence in i.classify().operand_occurrences()?{black_box(occurrence.role());seen+=1;}','seen+=i.classify().bench_roles()?;')
            build('borrow',src,fork='visit')
        if cmd=='tests':
            tests=(here/'combined.py').read_text().split("tests='")[1].split("'")[0].split()+['analysis_basic']
            for name in tests:
                args=['--test','-Copt-level=0']
                if name=='ssa_builder':
                    prop,=(W/'gtest/release/deps').glob('libproptest-*.rlib')
                    args+=['-L','dependency='+str(prop.parent),'--extern','proptest='+str(prop)]
                build('tc-'+name,(repo/f'crates/llvmkit-ir/tests/{name}.rs').read_text(),fork='tile',extra=args)
                sp.run([W/('tc-'+name),'--test-threads=1'],check=True)
            continue
        if cmd=='lift':
            for key,source in [('base',False),('prev','index'),('tile','tile')]:
                build(key+'steps',lift(),fork=source)
        if cmd=='scan':
            build('fixed',scan())
            build('tfixed',scan(),fork='tile')
            build('tscan',(W/'scan.rs').read_text(),fork='tile')
        if cmd.startswith('wide'):
            mode=cmd.split('-')[1]
            build('twide-'+mode,(here/'wide.rs').read_text(),mode,fork='tile')
