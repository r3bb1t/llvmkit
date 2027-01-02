"""Paired middle removal, sustained retirement and typed indirect calls."""
from consumers import *
import measure
def rust():
    s=(here/'wide.rs').read_text()
    a=s.index('    if s == "fp"')
    b=s.index('    let count = m.instruction_count()')
    return s[:a]+"""
    let ptr=ir.ptr_type_in::<0>();
    let sig=ir.function_type(ty,[ty.as_type(),ty.as_type(),ptr.as_type()])?;
    let f=k.globals().add_function_dyn("f0",sig,Linkage::External)?;
    let f=ir.resolve(f)?;
    let bb=f.append_basic_block(&mut k,"entry")?;
    let x=IntValue::<i64,_,_>::try_from(f.param(0)?)?;
    let y=IntValue::<i64,_,_>::try_from(f.param(1)?)?;
    let callee=PointerValue::<SpaceDyn,_,_>::try_from(f.param(2)?)?;
    let mut v=y.id();
    let b=IrBuilder::new_for::<Dyn>(&mut k).position_at_end(bb)?;
    if s=="indirect"{
        t1=tick();
        for _ in 0..n{
            let call=b.indirect_call::<fn(i64,i64)->i64,_,_,_>(callee,(x,b.resolve(v)?),"")?;
            v=b.resolve(call)?.result().id();
        }
        t2=tick();
        b.ret(v)?;
    }else{
        for _ in 0..n{b.int_add(x,y,"")?;}
        let mut cursor=iter::BlockCursor::at_start(b.into_insert_block());
        if s=="middle"{
            for _ in 0..n/2{cursor=cursor.step().unwrap().1;}
        }
        let (i,mut cursor)=cursor.step().unwrap();
        t1=tick();
        i.erase_from_parent(&mut k)?;
        if s=="prune"{
            for _ in 1..n/2{
                let (i,next)=cursor.step().unwrap().1.step().unwrap();
                i.erase_from_parent(&mut k)?;
                cursor=next;
            }
        }
        t2=tick();
        IrBuilder::new_for::<Dyn>(&mut k).position_at_end(cursor.into_block())?.ret(v)?;
    }
    t3=tick();
    uses=x.as_erased().num_uses()?;
    assert_eq!(uses,x.as_erased().users()?.count());
    assert_eq!(uses,if s=="indirect"{n}else if s=="middle"{n-1}else{n/2});
    """+s[b:]
def cpp():
    s=(here/'wide.cpp').read_text().replace('FunctionType::get(ty,{ty,ty},false);','FunctionType::get(ty,{ty,ty,b.getPtrTy()},false);')
    return s[:s.index('        Function *callee')] + """
        if(s=="indirect"){
            auto *target=FunctionType::get(ty,{ty,ty},false);
            t[1]=tick();
            for(U i=0;i<n;++i)v=b.CreateCall(target,f->getArg(2),{x,v});
            t[2]=tick();
        }else{
            for(U i=0;i<n;++i)b.CreateAdd(x,y);
            auto it=f->getEntryBlock().begin();
            if(s=="middle")std::advance(it,n/2);
            t[1]=tick();
            it=it->eraseFromParent();
            if(s=="prune")for(U j=1;j<n/2;++j){++it; it=it->eraseFromParent();}
            t[2]=tick();
        }
        b.CreateRet(v);
        t[3]=tick();
        uses=x->getNumUses();count=f->getInstructionCount();
        U check=0;
        for(auto *u:x->users())check+=u!=nullptr;
        if(check!=uses)std::exit(7);
""" +s[s.index('        t[4]=tick();'):]
def sets(t):
    return [(case(k,n),10 if n<=4096 else 4) for k in ('indirect','middle','prune') for n in ((256,4096) if k=='indirect' else (256,4096,32768))]
if __name__=='__main__':
    if 'build' in sys.argv:
        for name,f in [('base',False),('index','index'),('tile','tile')]:build(name+'edit',rust(),fork=f)
        (W/'late.cpp').write_text(cpp())
        sp.run(['bash',here/'cpp.sh','release','late'],cwd=W,check=True)
    if 'check' in sys.argv:
        sys.path.insert(0,'.')
        from audit import paired,verify
        for k in ('indirect','middle','prune'):
            for tag in ('base','index','tile'):
                ir=paired('late-release',tag+'edit',k,256)
                expected=3*256+7 if k=='indirect' else 7
                verify(ir+'define i64 @sum(i64 %a,i64 %b){%c=add i64 %a,%b ret i64 %c}\n',f'%r=call i64 @f0(i64 3,i64 7,ptr @sum)\n%bad=icmp ne i64 %r,{expected}')
    if 'time' in sys.argv:
        os.environ['SAMPLE_HOST']='evidence/placement.jsonl'
        measure.sets=sets
        for b in ('baseedit','indexedit','tileedit'):measure.run('modify','release','late-release',b)
