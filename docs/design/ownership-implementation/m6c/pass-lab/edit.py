"""Production edit/freshness probes. Only the ready graph enters edit timing."""
from profile import *
def sources():
    for n in (16,256,1024):
        t='define i64 @f0(i64 %x, i64 %y) {\nentry:\n%eq = add i64 %x, 0\n'+''.join(f'%s{i} = add i64 %eq, %y\n' for i in range(n))
        t+=f'br label %join\njoin:\n%res = phi i64 [%s{n-1}, %entry]\nret i64 %res\n}}\n'
        t+=(P/'inputs/chain32.ll').read_text().replace('@f0','@f1')
        (P/f'inputs/edit{n}.ll').write_text(t)
    old=(R/'crates/llvmkit-ir/tests/analysis_preservation.rs').read_text()
    split=old[old.index('struct SplitEntryPass;'):old.index('/// After a')]
    hd=Path('bench.rs').read_text().split('fn query(')[0]
    return hd+split+Path('edit.rs').read_text()
def prepare():
    src=sources()
    for k in ['kit','all']:compile_probe(k,src,k+'-edits')
def audit():
    for q in 'one each rauw insert split meta refuse'.split():
        for k in ['kit','all']:
            out=P/f'{k}.edit.ll'
            t=sp.run([P/(k+'-edits'),out],input=q+' 16 1 0\n',text=True,capture_output=True)
            print(k,q,t.returncode,t.stdout.split()[:2],t.stderr.strip(),flush=True)
            t.check_returncode()
            sp.run(['opt-22','-passes=verify','-disable-output',out],check=True)
            sp.run(['verify-uselistorder-22',out],check=True,stdout=sp.DEVNULL)
            from audit import execute
            assert execute(out)==execute(P/'inputs/edit16.ll')
            if q=='refuse':assert '%s0 = add i64 %x, %y' in out.read_text()
            if q=='split':assert '%entry.split ]' in out.read_text()
def timing():
    cases=[]
    more('one each rauw insert split meta refuse',[16,256],1,12,to=cases)
    more('rauw each',[1024],1,4,to=cases)
    measure('updates','kit-edits','all-edits',cases)
if __name__=='__main__':
 for name in sys.argv[1:]:globals()[name]()
