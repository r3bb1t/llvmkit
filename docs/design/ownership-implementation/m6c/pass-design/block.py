from repeat import *
def build():
    s=Path('../pass-lab/bench.rs').read_text().split('fn query(')[0]
    f=U/'block.rs'
    f.write_text(s.replace('../performance-lab/src/timer.rs',str(Path('../performance-lab/src/timer.rs').resolve()))+Path('block.rs').read_text())
    compile_driver(f,'blockall')
    dest=P/'blockkeep'
    if not dest.is_symlink():dest.symlink_to('blockall')
def check():
    for shape in ['many','edge','shared']:
        for n in (4,16,64):
            for r in (1,8):
                out=[]
                for name in ['blockall','blockkeep']:
                    f=U/(name+'.ll')
                    a=sp.run([P/name,f],input=f'query_{shape} {n} {r} 0\n',text=True,capture_output=True,check=True)
                    count,digest,trees=map(int,a.stdout.split()[:3])
                    assert trees==n*(1 if name=='blockkeep' else r+1)
                    sp.run(['verify-uselistorder-22',f],stdout=sp.DEVNULL,check=True)
                    assert execute(f)==execute(P/f'inputs/{shape}{n}.ll')
                    out.append((count,digest,norm(f)))
                    print(name,shape,n,r,a.stderr.strip(),flush=True)
                assert out[0]==out[1]
def timing():
    c=[]
    more('query_many query_edge query_shared',[16,64],1,8,to=c)
    more('query_many query_edge query_shared',[16,64],8,6,to=c)
    measure('block','blockall','blockkeep',c)
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
