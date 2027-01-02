from compile import *
from validate import check
from measure import run
variants=[('dense','native',[]),('pages','native',['--cfg','pages']),('split','native',['--cfg','split']),('dense','checked',[]),('dense','release',[])]
if sys.argv[1]=='build':
    src=Path('compact.rs').read_text()
    for name,profile,flags in variants:
        exe=name+'-'+profile
        build(exe,src,profile,ir=False,extra=flags)
        print(sp.run([W/exe],input='',capture_output=True,text=True,check=True).stderr.strip(),flush=True)
        build('test-'+exe,src,'release',ir=False,extra=flags+['-Coverflow-checks=yes','--test'])
        sp.run([W/('test-'+exe)],check=True)
elif sys.argv[1]=='check':
    for name,profile,_ in variants:
        check('llvm-native',name+'-'+profile,'kernel')
    check('llvm-native','dense-native','kextra')
elif sys.argv[1]=='measure':
    for name,profile,_ in variants:
        run('kernel',profile,'llvm-'+('release' if profile=='release' else 'native'),name+'-'+profile)
    run('kextra','native','llvm-native','dense-native')
    run('kernel','core','llvm-core','dense-native')
    run('kernel','overflow','dense-native','dense-checked')
