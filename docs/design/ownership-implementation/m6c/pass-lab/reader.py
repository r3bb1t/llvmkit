from profile import *
def build_readers():
    lab=Path.cwd()
    os.chdir('../dense-lab')
    sys.path.insert(0,'.')
    from reuse import reuse,source,flags
    for target in ['full','slot','page','wide']:
        code=source() if target in ('full','wide') else reuse()
        body=(lab/'reader.rs').read_text()
        if target in ('full','wide'):
            import re
            body=re.sub(r'g\.id\((pack\(j\)\?|here|0|1)\)\?',r'g.id(\1)',body)
        code=code[:code.index('fn bench(')]+body+'\n'+code[code.index('// Stage A2'):] if '// Stage A2' in code else code[:code.index('fn bench(')]+body
        src=P/(target+'.rs')
        src.write_text(code.replace('mod timer;',f'#[path="{lab.parent}/performance-lab/src/timer.rs"] mod timer;'))
        arg=flags['cache' if target=='page' else 'large' if target=='wide' else 'full']
        lib=max((W/'cargo/native/deps').glob('librustix-*.rlib'),key=lambda f:f.stat().st_mtime)
        sp.run(['rustc','--crate-name','readers','--edition=2024','-Copt-level=3','-Ctarget-cpu=native','-Clto=fat','-Ccodegen-units=1','-L','dependency='+str(lib.parent),'--extern','rustix='+str(lib),*[j for f in arg.split() for j in ('--cfg',f)],src,'-o',P/target],check=True)
        for k in ('scan_add','fixed_add','users_add','resolve_add','random_add','dce_dead','dce_star','churn_star','bits_add','sparse_add','hash_add'):
            f=P/(target+'.ll')
            ans=sp.check_output([P/target,f],input=f'{k} 512 1 0\n',text=True)
            print(target,k,ans.split()[:2],flush=True)
            sp.run(['opt-22','-passes=verify','-disable-output',f],check=True)
    os.chdir(lab)
def readers():
    small=[];compare=[];side=[]
    more('scan_add users_add fixed_add roles_add resolve_add',[512,4096],16,10,to=small)
    more('dce_dead dce_star',[128,1024],1,12,to=small)
    more('scan_add raw_add random_add resolve_add users_add churn_star fixed_add',[4096,65536],16,4,to=compare)
    more('dce_dead dce_star',[4096,65536],1,4,to=compare)
    more('bits_add sparse_add hash_add',[256,4096,65536],3,6,to=side)
    measure('slice','ref-native','slot',small)
    for worker in ('page','full','wide'):measure('reader'+worker,'slot',worker,compare)
    measure('sets','slot','page',side)
if __name__=='__main__':
 for name in sys.argv[1:]:globals()[name]()
