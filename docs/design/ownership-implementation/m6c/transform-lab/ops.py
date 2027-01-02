from audit import *
for key in ('flat','fixed'):
    flags=['--cfg',key,'--cfg','splice','--cfg','reverse','--cfg','key','-Copt-level=3','-Coverflow-checks=yes']
    exe=X/'ops'
    lib=X/'libtransformlab.rlib'
    rust=['rustc','--edition=2024',*flags,'--cfg','feature="oracle"']
    sp.run([*rust,'--crate-name','transformlab','--crate-type=rlib','graph.rs','-o',lib],check=True)
    sp.run([*rust,'--extern','transformlab='+str(lib),'opclient.rs','-o',exe],check=True)
    parts=sp.check_output([exe],text=True).split('; ---after---')
    assert len(parts)==3
    previous=None
    for i,src in enumerate(parts):
        f=X/'ops.ll';f.write_text(src)
        v,n=verify(f)
        print(key,i,n,hashlib.sha256(v.encode()).hexdigest())
        if previous is not None:assert previous[0]!=v and previous[1]==n
        previous=(v,n)
    print('ordered swap, deletion, retained cache, changed dependency, duplicate occurrences and audit passed')
