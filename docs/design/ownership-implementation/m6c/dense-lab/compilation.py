from consumers import *
import re
def timed(label,cmd,cwd=N):
    t=time.monotonic()
    p=sp.Popen(cmd,cwd=cwd,stdout=sp.DEVNULL)
    _,status,u=os.wait4(p.pid,0)
    p.returncode=os.waitstatus_to_exitcode(status)
    print(json.dumps([label,round(time.monotonic()-t,4),round(u.ru_utime+u.ru_stime,4),u.ru_maxrss,p.returncode]),flush=True)
    assert p.returncode==0
def alternatives():
    lib=dep('rustix','native')
    raw=(W/'full-native.rs').read_text()
    cfg=[k for f in flags['full'].split() for k in ('--cfg',f)]
    base=['rustc','--crate-name','probe','--edition=2024','-L','dependency='+str(lib.parent),'--extern','rustix='+str(lib),'-Copt-level=3','-Ctarget-cpu=native','-Ccodegen-units=1',*cfg]
    train=N/'training';train.mkdir()
    for profile in ['outline','thin','train','pgo']:
        src=N/(profile+'.rs')
        src.write_text(raw.replace('#[inline]\n    fn emit','#[inline(never)]\n    fn emit') if profile=='outline' else raw)
        opt=['-Clto='+('thin' if profile=='thin' else 'fat')]
        if profile=='train':opt.append('-Cprofile-generate='+str(train))
        if profile=='pgo':
            sp.run(['llvm-profdata-22','merge',train,'-o',N/'train.profdata'],check=True)
            opt.append('-Cprofile-use='+str(N/'train.profdata'))
        exe=W/(profile+'-native')
        timed(profile,[*base,*opt,src,'-o',exe])
        if profile=='train':
            sp.run([exe],input='high 16384 1 32\nbounded 1024 8 64\nliteral 768 1 768\nmixed 1024 1 64\n',text=True,check=True,stdout=sp.DEVNULL)
def build_times():
    for key in ['baseline','tile']:
        if key=='baseline' and (N/'down-baseline').exists():continue
        path=here if key=='baseline' else Path((N/'tile/path').read_text())
        env=['env','CARGO_TARGET_DIR='+str(N/('clean-'+key))]
        for name,cmd in [('metadata',['check']),('clean',['build']),('noop',['build'])]:
            timed(key+'-'+name,env+['cargo',*cmd,'--locked','--bin','speed','--release','-j2'],path)
        out=N/('down-'+key);out.mkdir()
        src=out/'driver.rs'
        base=(W/'tilesteps.rs').read_text()
        lib=select('llvmkit_ir','release','tile' if key=='tile' else False)
        cmd=['rustc','--crate-name','down','--edition=2024','-L','dependency='+str(lib.parent),'--extern','rustix='+str(dep('rustix')),'--extern','llvmkit_ir='+str(lib),src,'-Copt-level=1','-Cincremental='+str(out/'inc')]
        src.write_text(base)
        for label in ('first','touch','edit'):
            if label=='edit':src.write_text(base.replace('i as i32+1','i as i32+3'))
            timed(key+'-'+label,[*cmd,'-o',out/'step'])
        timed(key+'-meta',[*cmd,'--emit=metadata','-o',out/'step.rmeta'])
        timed(key+'-object',[*cmd,'--emit=obj','-o',out/'step.o'])
        # Save actual duration for the linker, including the compiler driver.
        wrap=out/'ld.py'
        wrap.write_text("""#!/usr/bin/env python3
import time,sys,subprocess
t=time.monotonic()
subprocess.run(['cc',*sys.argv[1:]],check=True)
open(sys.argv[0]+'.wall','w').write(str(time.monotonic()-t))
""")
        wrap.chmod(0o755)
        timed(key+'-relink',[*cmd,'-Clinker-flavor=gcc','-Clinker='+str(wrap),'-o',out/'relink'])
def retry():
    out=N/'down-baseline'
    wrap=out/'driver-wrapper'
    wrap.write_text((out/'ld.py').read_text().replace("print('link-wall',time.monotonic()-t,file=sys.stderr)","open(sys.argv[0]+'.wall','w').write(str(time.monotonic()-t))"))
    wrap.chmod(0o755)
    lib=select('llvmkit_ir')
    timed('baseline-relink-fixed',['rustc','--crate-name','down','--edition=2024','-L','dependency='+str(lib.parent),'--extern','rustix='+str(dep('rustix')),'--extern','llvmkit_ir='+str(lib),out/'driver.rs','-Copt-level=1','-Cincremental='+str(out/'inc'),'-Clinker-flavor=gcc','-Clinker='+str(wrap),'-o',out/'relink'])
if __name__=='__main__':
    for s in sys.argv[1:]:globals()[s]()
