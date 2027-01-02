"""Second paired run. Fence fixture admission before t0, time a whole sequence as one action."""
from trials import *
import bridge
def build():
    s=(bridge.path/'bench.rs').read_text()
    i=s.index('    assert!(matches!(task,')
    j=s.index('    let entry_counts=',i)
    screen=s[i:j].replace('|"simp") && reps==1','|"simp"|"dompipe") && (1..=8).contains(&reps)')
    s=(s[:i]+s[j:]).replace('    let t0 = tick();',screen+'    let t0 = tick();')
    s=s.replace('    let mut pipeline =','''    let series=vec![program;reps].join(",");
    let program=series.as_str();
    if out.is_some(){
       let callbacks=PassInstrumentationCallbacks::new();
       callbacks.register_before_analysis_callback(|n|eprintln!("computed {n}"));
       a.set_function_instrumentation(callbacks);
    }
    let mut pipeline =''')
    s=s.replace('../performance-lab/src/timer.rs',str(Path('../performance-lab/src/timer.rs').resolve()))
    f=U/'series.rs';f.write_text(s)
    compile_driver(f,'series')
def compile_driver(f,name,base=U/'proof'):
    deps=P.parent/'cargo/native/deps'
    args=['rustc','--crate-name','repeatpass','--edition=2024','-Copt-level=3','-Clto=fat','-Ccodegen-units=1','-Ctarget-cpu=native','-L','dependency='+str(deps)]
    for lib in ['llvmkit_ir','llvmkit_transforms','llvmkit_asmparser','rustix']:
        def eligible(p):
            k=p.stem[3:]
            if lib=='rustix':
                import json
                return 'use-libc' not in json.loads((deps.parent/'.fingerprint'/k/'lib-rustix.json').read_text())['features']
            return str(base/'crates') in p.with_name(k+'.d').read_text()
        sel=max((q for q in deps.glob('lib'+lib+'-*.rlib') if eligible(q)),key=lambda a:a.stat().st_mtime)
        args+=['--extern',lib+'='+str(sel)]
    sp.run([*args,f,'-o',P/name],check=True)
def cpp():
    ref=Path('../pass-lab/ref.cpp').read_text().replace('auto pipeline=program(task);','auto pipeline=program(task);for(int i=1;i<repeat;i++)pipeline+=","+program(task);')
    ref=ref.replace(' PassBuilder pb',' if(argc>1)pic.registerBeforeAnalysisCallback([](StringRef s,Any){errs()<<"computed "<<s<<"\\n";});\n PassBuilder pb')
    (U/'seq.cpp').write_text(ref)
    code=Path('../pass-lab/ref.sh').read_text().replace('ref.cpp',str(U/'seq.cpp')).replace('ref-$mode','ref-series')
    sp.run(['bash','-c',code,'_','native'],check=True)
def check():
    from collections import Counter
    for task in ('pipe','dompipe'):
        for kind in ('many','shared','edge','fallback'):
            before=P/f'inputs/{kind}16.ll'
            expected=execute(before)
            for reps in (1,8):
                output=[]
                for name in ('series','ref-series'):
                    f=U/f'{name}.ll'
                    z=sp.run([P/name,f],input=f'{task}_{kind} 16 {reps} 0\n',text=True,capture_output=True)
                    assert z.returncode==0,(name,z.stderr[-800:])
                    sp.run(['verify-uselistorder-22',f],stdout=sp.DEVNULL,check=True)
                    assert execute(f)==expected
                    output.append(norm(f))
                    print(name,task,kind,reps,'answers',expected,dict(Counter(z.stderr.splitlines())),flush=True)
                assert output[0]==output[1]
def timing():
    c=[]
    more('pipe_many pipe_shared pipe_edge dompipe_many dompipe_edge dompipe_shared',[16,64],1,8,to=c)
    more('pipe_many dompipe_edge dompipe_many dompipe_shared',[16,64],8,6,to=c)
    more('dompipe_many dompipe_edge pipe_many',[512],1,4,to=c)
    measure('series','ref-series','series',c)
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
