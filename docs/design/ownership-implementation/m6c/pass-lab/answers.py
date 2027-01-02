"""Uncompressed answers off-clock. Compare each mask and each selected memory definition."""
from profile import *
def build():
    s=Path('bench.rs').read_text().replace('sum = sum.rotate_left','eprintln!("{}",bits.unwrap());sum = sum.rotate_left')
    s=s.replace('let (m, uses) = if task == "typed"',"""
    fn oracle(mem: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
        mem.verify()?;
        let entry=mem.function().entry_block()?.unwrap();
        let items:Vec<_>=entry.instructions()?.collect();
        for j in (4..items.len()).step_by(4) {
            assert_eq!(mem.load_clobber(items[j])?,Some(MemoryVersion::Definition(items[j-2].to_erased().id())));
            eprintln!("{}",j-2);
        }
        Ok(())
    }
    let (m,uses)=if task=="check"{
        let f=m.function_dyn("f0").unwrap();
        (run_function_pass(inspect_function(oracle),m,f,&mut a)?.unverify(),0)
    }else if task=="typed" """)
    for kind in ('kit','all'):compile_probe(kind,s,kind+'-answers')
def cpp():
    s=Path('ref.cpp').read_text().replace('sum=((sum<<7)',r'cerr<<bits.getZExtValue()<<endl;sum=((sum<<7)')
    s=s.replace('if(task=="alias"){',"""
    if(task=="check"){
        auto &ms=fam.getResult<MemorySSAAnalysis>(f).getMSSA();
        auto &entry=f.getEntryBlock();
        int j=0;
        for(auto &i:entry){
            if(isa<LoadInst>(i)){
                auto *d=ms.getWalker()->getClobberingMemoryAccess(&i);
                auto *actual=dyn_cast<MemoryDef>(d);
                if(!actual||actual->getMemoryInst()!=i.getPrevNode()->getPrevNode())abort();
                cerr<<j-2<<endl;
            }
            ++j;
        }
    }
    else if(task=="alias"){""")
    (P/'ans.cpp').write_text(s)
    script=Path('ref.sh').read_text().replace('ref.cpp','"$P/ans.cpp"').replace('ref-$mode','ref-answers')
    sp.run(['bash','-c',script,'_','release'],check=True)
def check():
    for k in ['demand_bits','known_bits','check_mem','alias_alloc','cfg_diamond','reach_diamond','phi_diamond','tree_diamond']:
        for n in ([4,64,256] if k!='tree_diamond' else [4,16,64]):
            results=[]
            for w in ['ref','kit','all']:
                p=sp.run([P/(w+'-answers')],text=True,input=f'{k} {n} 1 0\n',capture_output=True)
                assert p.returncode==0,(w,k,n,p.stderr[-512:])
                results.append((int(p.stdout.split()[1]),list(map(int,p.stderr.split()))))
            count,answers=results[0]
            print(k,n,len(answers),answers[:3],answers[-1:],count,results[0]==results[1]==results[2],flush=True)
            assert results[0]==results[1]==results[2]
            if k.startswith('known'):assert answers==[2**64-1-(i%127+1) for i in range(n)]
            if k.startswith('demand'):assert answers==[2**64-1]*n
            if k.startswith('check'):assert answers==list(range(2,4*n,4))
            if k.startswith('alias'):assert count==n*(n-1)//2
            if k.startswith('cfg'):assert count==8*n
            if k.startswith('reach'):assert count==3*n+1
            if k.startswith('phi'):assert count==n*2
            if k.startswith('tree'):assert count==1+3*n*(n+3)//2
if __name__=='__main__':
    for name in sys.argv[1:]:globals()[name]()
