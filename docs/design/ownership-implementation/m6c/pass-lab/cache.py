from run import *
def build():
    w=P.parent
    lib=max((w/'cargo/native/deps').glob('librustix-*.rlib'),key=lambda f:f.stat().st_mtime)
    text=(P/'slot.rs').read_text()
    src=P/'cache.rs'
    src.write_text(text[:text.index('// Private typed projections')]+Path('cache.rs').read_text()+'\n'+text[text.index('// Stage A2'):])
    for name in ['clear','local','delta']:
        sp.run(['rustc','--crate-name','cache','--edition=2024','-Copt-level=3','-Clto=fat','-Ccodegen-units=1','-Ctarget-cpu=native','-L','dependency='+str(lib.parent),'--extern','rustix='+str(lib),*[v for k in ['directory','ordered','typed','custom',name]for v in ['--cfg',k]],src,'-o',P/name],check=True)
        sp.run([P/name,'test'],text=True,input='hot 128 32 8\nround 256 32 8\n',check=True)
    for name in ('local','delta'):
        code=Path('ref.sh').read_text().replace('ref.cpp','cache.cpp').replace('ref-$mode','llvm'+name).replace('--libs passes asmparser','--libs core')
        if name=='delta':code=code.replace('-DNDEBUG','-DNDEBUG -DDELTA')
        sp.run(['bash','-c',code,'_','core'],check=True)
def timing():
    c=[]
    more('hot round',[32,512],63,16,to=c)
    more('hot round',[4096],17,8,to=c)
    for tag,a,b in [('locality','clear','local'),('delta','local','delta'),('same','llvmdelta','delta'),('localref','llvmlocal','local'),('upper','llvmlocal','delta')]:
        measure(tag,a,b,c)
if __name__=='__main__':
 for name in sys.argv[1:]:globals()[name]()
