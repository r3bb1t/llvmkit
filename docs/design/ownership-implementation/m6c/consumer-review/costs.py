"""Linux, rustc 1.96. No change to production crates or workspace dependencies."""
import subprocess as sp,tempfile,hashlib,time,statistics as st,sys,re,json,os
from pathlib import Path
from real import libs
def command(args,**kw):
    return sp.check_output(args,text=True,**kw)
def probe(d):
    # Compile a separate, pinned, dependency-free allocator instrument (never linked into LLVMKit).
    data=d/'stats.crate'
    archive=os.environ.get('STATS_ALLOC_CRATE')
    if archive: data=Path(archive)
    else:
        sp.run(['curl','-fsSL','https://static.crates.io/crates/stats_alloc/stats_alloc-0.1.10.crate','-o',data],check=True)
    assert hashlib.sha256(data.read_bytes()).hexdigest()=='5c0e04424e733e69714ca1bbb9204c1a57f09f5493439520f9f68c132ad25eec'
    sp.run(['tar','-xzf',data,'-C',d],check=True)
    out=d/'libstats_alloc.rlib'
    command(['rustc','--crate-name','stats_alloc','--crate-type=lib','--edition=2018','-O',d/'stats_alloc-0.1.10/src/lib.rs','-o',out])
    return out
def actual(d):
    lib=libs()['llvmkit_ir']
    src=d/'real.rs'
    src.write_text("""use llvmkit_ir::*;
    fn probe<T>(name:&str){println!("production {name} size={} align={}",size_of::<T>(),align_of::<T>());}
    fn main(){
    probe::<PointerValue<'static,Space<3>,DynBrand>>("opaque");
    probe::<TypedPointerValue<'static,i32,Space<3>,DynBrand>>("typed");
    probe::<PointerValueId<Space<3>,DynBrand>>("opaque ID");
    probe::<TypedPointerValueId<i32,Space<3>,DynBrand>>("typed ID");
    }""")
    command(["rustc","--edition=2024",src,"-L","dependency="+str(lib.parent/"deps"),"--extern","llvmkit_ir="+str(lib),"-o",d/"real"])
    print(command([d/"real"]),end="")
def surface(d):
    log=command(['cargo','build','--release','--locked','--message-format=json'])
    lib=next(Path(v["filenames"][0]) for v in map(json.loads,log.splitlines()) if v.get("target",{}).get("name")=="surface" and v["reason"]=="compiler-artifact")
    base=['rustc','--edition=2024','-C','overflow-checks=yes','-L','dependency='+str(lib.parent/'deps'),'--extern','surface='+str(lib),'--out-dir',d]
    command([*base,'--extern','stats_alloc='+str(probe(d)),'metrics.rs','-O'])
    print(command([d/'metrics']),end="")
    base+=['--crate-type=lib','--crate-name','meter']
    command([*base,'leaf.rs','--emit=llvm-ir','-O'])
    raw=(d/'meter.ll').read_text()
    assert not any(x in raw for x in ('rust_alloc','panic','unwrap_failed'))
    subset='\n'.join(l for l in raw.splitlines() if l.startswith(('define ','; meter::','@_ZN','@_R','  %','  tail call','  ret','  br ')))
    print('optimized host excerpts (metadata, labels and some instructions omitted)')
    print(subset)
    print('rustc caller trials (warm, milliseconds)')
    src=d/'dispatch.rs'
    for mode in ['metadata','obj']:
        costs={k:[] for k in ('surface','canonical','shared')}
        for iteration in range(8):
            keys=list(costs)
            for k in keys[iteration%3:]+keys[:iteration%3]:
                p='use surface::*;\n#[inline(never)] '
                p+=('fn slot<T:Type<Key:Static>>(n:u32)->u32{n ^ T::Key::BITS}' if k!='shared'
                    else 'fn slot(n:u32,b:u32)->u32{n ^ b}')
                for i,t in enumerate(['i8','u8','I<8>','i16','u16','I<16>','i32','u32','I<32>','i64','u64','I<64>','i128','u128','I<128>','I<37>','I<137>']*6):
                    a=dict(surface=f'slot::<{t}>(n)',canonical=f'slot::<<{t} as Type>::Key>(n)',shared=f'slot(n,<<{t} as Type>::Key as Static>::BITS)')[k]
                    p+=f'\npub fn use_{i}(n:u32)->u32{{{a}}}'
                src.write_text(p)
                if iteration==0 and mode=='obj':
                    for opt in (0,3):
                        command([*base,src,'--emit=llvm-ir','-C',f'opt-level={opt}'])
                        ll=(d/'meter.ll').read_text()
                        print(k,'opt',opt,'slot bodies',len(re.findall(r'; meter::slot[^\n]*\n[^\n]*\ndefine ',ll)))
                start=time.perf_counter_ns()
                command([*base,src,'--emit='+mode,'-O'])
                if iteration:costs[k].append(round((time.perf_counter_ns()-start)/1e6,1))
        for k,r in costs.items():print(mode,k,'median',st.median(r),'samples',r)
if __name__=="__main__":
    print(command(['rustc','--version']),end='')
    with tempfile.TemporaryDirectory() as folder:
        (actual if '--real' in sys.argv else surface)(Path(folder))
