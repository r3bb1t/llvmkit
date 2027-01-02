import sys
sys.path.insert(0,'../pass-lab')
from profile import *
from audit import norm
import re
U=Path(os.environ['U'])
def build():
    source=Path('lifter.rs').read_text().replace('@EXAMPLE@',str(R/'crates/llvmkit-ir/examples/lifter_session/src/main.rs'))
    compile_probe('kit',source,'lifter-pass')
def check():
    sp.run([P/'lifter-pass'],check=True)
    sp.run(['opt-22','-passes=function(instsimplify,dce)','-verify-each','-S',U/'before.ll','-o',U/'upstream.ll'],check=True)
    for name in ('before','after','reparsed','upstream'):
        f=U/(name+'.ll')
        s=norm(f)
        sp.run(['verify-uselistorder-22',f],stdout=sp.DEVNULL,check=True)
        fn=re.search(r'define .*?i32 @([^ (]+)\(\)',s)[1]
        z=sp.run(['lli-22','--entry-function='+fn,f])
        assert z.returncode==15,(fn,z.returncode)
        print(name,fn,z.returncode,'lines',len(s.splitlines()))
    assert norm(U/'after.ll')==norm(U/'reparsed.ll')
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
