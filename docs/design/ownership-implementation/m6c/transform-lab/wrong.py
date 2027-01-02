"""Show a concrete difference that neither the verifier nor a structural authority can catch."""
from audit import *
exe=X/'wrong'
sp.run(['rustc','--edition=2024','--extern','transformlab='+str(X/'page/libtransformlab.rlib'),'wrong.rs','-o',exe],check=True)
parts=sp.check_output([exe],text=True).split('; ---after---')
assert len(parts)==2
for i,src in enumerate(parts):
    f=X/'wrong.ll'
    f.write_text(src+'\ndefine i32 @main(){\n%a=call i64 @f0(i64 9,i64 4)\n%b=trunc i64 %a to i32\nret i32 %b\n}\n')
    print(canonical(f))
    sp.run(['verify-uselistorder-22',f],stdout=sp.DEVNULL,check=True)
    s=sp.run(['lli-22',f])
    assert s.returncode==[13,4][i]
    print('execution',s.returncode)
