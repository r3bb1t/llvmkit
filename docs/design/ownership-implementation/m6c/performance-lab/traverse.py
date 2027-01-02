from compile import *
from measure import run
from validate import check
import hashlib
if sys.argv[1]=='build':
    src=Path('wide.rs').read_text()
    src=src[:src.index('    let (t1,')] + """
    let f=k.globals().add_typed_function::<i64,(i64,i64),_>("f0",Linkage::External)?;
    let f=ir.resolve(f)?;
    let bb=f.append_basic_block(&mut k,"entry")?;
    let (x,y)=f.params();
    let mut v=y.id();
    let b=f.builder(&mut k).position_at_end(bb)?;
    for _ in 0..n{v=b.int_add(x,v,"")?;}
    b.ret(v)?;
    let t1=tick();
    let mut seen=0;
    match s{
        "inst"=>for bb in f.as_function().basic_blocks()?{
            for i in bb.instructions()?{black_box(i.classify());seen+=1;}
        },
        "operands"=>for bb in f.as_function().basic_blocks()?{
            for i in bb.instructions()?{
                for occurrence in i.classify().operand_occurrences()?{black_box(occurrence.role());seen+=1;}
            }
        },
        "reverse"=>for user in x.as_erased().users()?{black_box(user.classify());seen+=1;},
        _=>panic!("harness case")
    }
    let t2=tick();
    let t3=tick();
    let uses=seen;
    """+src[src.index('    let count = m.instruction_count()'):]
    cpp=Path('wide.cpp').read_text()
    cpp=cpp[:cpp.index('        t[1]=tick();')]+"""
        for(U i=0;i<n;++i)v=b.CreateAdd(x,v);
        b.CreateRet(v);
        t[1]=tick();
        volatile unsigned key;
        if(s=="inst"){
            for(auto &bb:*f)for(auto &i:bb){key=i.getOpcode();++uses;}
        }else if(s=="operands"){
            for(auto &bb:*f)for(auto &i:bb)for(auto &o:i.operands()){key=o.getOperandNo();++uses;}
        }else if(s=="reverse"){
            for(auto *u:x->users()){key=cast<Instruction>(u)->getOpcode();++uses;}
        }else std::exit(5);
        t[2]=tick();
        t[3]=tick();
        count=f->getInstructionCount();
    """+cpp[cpp.index('        t[4]=tick();'):]
    (W/'traverse.cpp').write_text(cpp)
    sp.run(['bash',here/'cpp.sh','release','traverse'],cwd=W,check=True)
    for exe,fork in [('scan',False),('iwscan','index')]:build(exe,src,fork=fork)
    path=W/'walk.ll'
    for (_,s,n,_,_),_ in sets('scans'):
        bodies=[]
        for exe in ['traverse-release','scan','iwscan']:
            out=sp.check_output([W/exe,path],input=f'{s} {n} 1 {n}\n',text=True,env=dict(os.environ,LK_ABLATION='55'))
            assert list(map(int,out.split()[:2]))==[n+1,dict(inst=n+1,operands=n*2+1,reverse=n)[s]]
            raw=path.read_text()
            bodies.append(raw[raw.index('define '):].strip())
        assert bodies[0]==bodies[1]==bodies[2]
        sp.run(['opt-22','-passes=verify','-disable-output',path],check=True)
        print(s,n,hashlib.sha256(bodies[0].encode()).hexdigest()[:16],flush=True)
else:
    for name in ['scan','iwscan']:run('scans','release','traverse-release',name)
    run('lift','release','lift','iwlift')
