from trials import *
def build(hybrid=False):
    w=P.parent
    lib=max((w/'cargo/native/deps').glob('librustix-*.rlib'),key=lambda f:f.stat().st_mtime)
    text=(P/'slot.rs').read_text()
    src=U/'flow.rs'
    src.write_text(text[:text.index('fn read(g:')]+Path('flow.rs').read_text()+'\n'+text[text.index('// Stage A2'):])
    for name in (['hybrid'] if hybrid else ['rescan','maintain']):
        sp.run(['rustc','--crate-name','chain','--edition=2024','-Copt-level=3','-Clto=fat','-Ccodegen-units=1','-Ctarget-cpu=native','-L','dependency='+str(lib.parent),'--extern','rustix='+str(lib),*[v for k in ['directory','ordered','typed','custom',name]for v in ['--cfg',k]],src,'-o',P/name],check=True)
        if hybrid:continue
        code=Path('../pass-lab/ref.sh').read_text().replace('ref.cpp','flow.cpp').replace('ref-$mode','llvm'+name).replace('--libs passes asmparser','--libs core')
        if name=='maintain':code=code.replace('-DNDEBUG','-DNDEBUG -DMAINTAIN')
        sp.run(['bash','-c',code,'_','core'],check=True)
def check(hybrid=False):
    for key in ['stop','tail','carry']:
        for n in (2,7,128,4096):
            for r in (1,9,23):
                vals=[]
                for name in ['rescan','maintain','llvmrescan','llvmmaintain']+(['hybrid'] if hybrid else []):
                    out=sp.check_output([P/name,'test'],text=True,input=f'{key} {n} {r} 0\n')
                    count,digest,rows=map(int,out.split()[:3])
                    vals.append(digest)
                    assert count==8*n and rows==r*(n if key=='carry' or name.endswith('rescan') else 1)
                assert len(set(vals))==1
                print(key,n,r,*vals)
def timeflow():
    c=[]
    more('stop tail carry',[32,512],95,14,to=c)
    more('stop tail carry',[4096],31,6,to=c)
    for name,a,b in [('update','rescan','maintain'),('llvmupdate','llvmrescan','llvmmaintain'),('matching','llvmmaintain','maintain'),('fullscan','llvmrescan','rescan')]:
        measure(name,a,b,c)
def adapt():
    build(True)
    check(True)
    c=[]
    more('stop tail carry',[512],95,14,to=c)
    more('stop tail carry',[4096],31,8,to=c)
    measure('adaptive','rescan','hybrid',c)
    measure('again','maintain','hybrid',c)
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
