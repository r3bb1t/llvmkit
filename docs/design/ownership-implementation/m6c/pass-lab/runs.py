"""Specialize the same ordered walk inside the previous stamped representations."""
from run import *
def adaptive():build(True)
def build(adapt=False):
    lib=max((P.parent/'cargo/native/deps').glob('librustix-*.rlib'),key=lambda f:f.stat().st_mtime)
    text=(P/'slot.rs').read_text()
    i=text.index('            let mut k = pack(2)?;')
    j=text.index('                match s {',i)
    end=text.index('                k = row.links[1];',j)
    text=text[:i]+'walk(g,|row|{\n'+text[j:end]+'Ok(())})?;\n'+text[text.index('        }\n    }\n    opaque(n);',end):]
    assert text.count('    let t3 = tick();')==1
    text=text.replace('    let t3 = tick();','    if out.is_some(){check_run(&g,n)?;} let t3=tick();')
    src=P/'runs.rs'
    src.write_text(text+'\n'+Path('runs.rs').read_text())
    for name in (['adaptpage'] if adapt else ['runflat','runpage']):
        args='directory ordered typed custom'+(' pages big' if name.endswith('page') else '')+(' adapt' if adapt else '')
        sp.run(['rustc','--crate-name','readers','--edition=2024','-Copt-level=3','-Ctarget-cpu=native','-Clto=fat','-Ccodegen-units=1','-L','dependency='+str(lib.parent),'--extern','rustix='+str(lib),*[j for f in args.split() for j in ('--cfg',f)],src,'-o',P/name],check=True)
        for task in ('fixed_add','roles_add','churn_star'):
            for n in (256,4094,4096,65536):
                path=P/'runs.ll'
                out=sp.check_output([P/name,path],input=f'{task} {n} 3 0\n',text=True)
                print(name,task,n,*out.split()[:2],flush=True)
                sp.run(['opt-22','-passes=verify','-disable-output',path],check=True)
def timing():
    c=[]
    more('scan_add fixed_add roles_add churn_star',[4096,65536],16,4,to=c)
    for t,a,b in [('flatwalk','slot','runflat'),('pagewalk','page','runpage'),('segments','runflat','runpage')]:measure(t,a,b,c)
def last():
    c=[]
    more('scan_add fixed_add churn_star',[4096,65536],16,6,to=c)
    measure('adaptive','page','adaptpage',c)
if __name__=='__main__':
    for name in sys.argv[1:]:globals()[name]()
