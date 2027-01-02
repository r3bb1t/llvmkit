"""Private harnesses only. Link the same dependencies as the locked Cargo build."""
from measure import *
import json,time
here=Path(__file__).resolve().parent
repo=here.parents[4]
def dep(name,mode='release',fork=False):
    base=W/'cargo'/mode
    libs=[]
    for f in (base/'deps').glob('lib'+name+'-*.rlib'):
        target=f.stem[3:]
        if name=='llvmkit_ir':
            if str((W/'index' if fork=='index' else W/'copy' if fork else repo)/'crates/llvmkit-ir/src/lib.rs') not in f.with_name(target+'.d').read_text(): continue
        if name=='rustix':
            features=json.load(open(base/'.fingerprint'/target/'lib-rustix.json'))['features']
            if 'use-libc' in features:continue
        libs.append(f)
    assert len(libs)==1,libs
    return libs[0]
def build(name,source,mode='release',fork=False,ir=True,extra=()):
    fmt='release' if mode=='release' else 'native'
    lib=dep('rustix',fmt)
    src=W/(name+'.rs')
    src.write_text(source.replace('mod timer;',f'#[path="{here}/src/timer.rs"] mod timer;'))
    run=['rustc','--crate-name','probe','--edition=2024','-L','dependency='+str(lib.parent),'--extern','rustix='+str(lib)]
    if ir:run+=['--extern','llvmkit_ir='+str(dep('llvmkit_ir',fmt,fork))]
    if fmt=='native':run+=['-Copt-level=3','-Ctarget-cpu=native','-Clto=fat','-Ccodegen-units=1']
    else:run+=['-Copt-level=1']
    if mode=='checked':run+=['-Coverflow-checks=yes']
    now=time.monotonic()
    sp.run([*run,*extra,src,'-o',W/name],check=True)
    print(name,round(time.monotonic()-now,3),flush=True)
