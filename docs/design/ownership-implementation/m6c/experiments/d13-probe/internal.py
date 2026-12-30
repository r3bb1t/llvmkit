"""Compare the queue implementations by compiling temporary in-memory Rust probes.
A deliberately injected bad edit is a negative control, never installed in the model.
"""
from pathlib import Path
import json
import os
import subprocess as sp
import sys
os.chdir(Path(__file__).resolve().parent)
tc=sys.argv[1] if len(sys.argv)>1 else 'stable'
if not tc.replace(".", "").isalnum():
    sys.exit("expected a rustup toolchain name")
target=Path("target","probe-"+tc)
os.environ["CARGO_TARGET_DIR"]=str(target.resolve())
cargo=["cargo","+"+tc]
print(sp.check_output(["rustc","+"+tc,"-V"],text=True).strip(),flush=True)
rows=sp.check_output(cargo+["build","--workspace","--locked","--message-format=json"],text=True)
dep=next(f for r in map(json.loads,rows.splitlines()) if r.get("target",{}).get("name")=="generativity"
         for f in r.get("filenames",[]) if f.endswith(".rlib"))
work=target/"internal"
work.mkdir(parents=True,exist_ok=True)
rustc=["rustc","+"+tc,"--edition=2024","-A","warnings","--extern","generativity="+str(dep),"-o",str(work/"case"),"--error-format=short"]
def case(name,source,expect=None,needle=None):
    path=work/(name+".rs")
    path.write_text(source)
    r=sp.run(rustc+[str(path)],capture_output=True,text=True,timeout=60)
    if expect:
        assert r.returncode and expect in r.stderr,(name,r.stderr)
        msg="rejected "+expect
    else:
        assert r.returncode==0,(name,r.stderr)
        r=sp.run([str(work/"case")],capture_output=True,text=True,timeout=30)
        if needle:
            assert r.returncode and needle in r.stderr,(name,r.stderr)
            msg="compiled, deliberate corruption detected by "+needle
        else:
            assert r.returncode==0,(name,r.stderr)
            msg=r.stdout.strip().replace("\n"," / ")
    (work/(name+".txt")).write_text(r.stdout+r.stderr)
    print(name,msg,flush=True)
lib=Path("graph/src/lib.rs").read_text()
retained=Path("graph/src/retained.rs").read_text()
storage=Path("graph/src/retained/storage.rs").read_text()
plain=Path('graph/examples/opaque.rs').read_text()
probe="""
pub fn exercise()->Result<()> {
    make_guard!(key);
    let (mut f,mut entry)=Function::new(key)?;
    let a=f.arg();
    let cond=entry.builder(&mut f).icmp_gt(a,0)?;
    let (mut left,right)=entry.cond_br_new(&mut f,cond)?;
    let x=left.int_add(&mut f,a,a)?;
    let mut l=left.bind(x);
    let mut r=right.bind(a);
    CHANGE
    let (mut ir,slot)=r.builder(&mut f);
    let value=slot.get();
    let id=value.id();
    let _=ir.int_add(value,a)?;
    let verdict=ir.available(id);
    println!("add accepted, equals left result = {}, independent availability check = {:?}",id==x.id(),verdict.map(|_|()));
    Ok(())
}
"""
def inject(change,inner=False):
    expr=probe.replace("CHANGE",change)
    core=storage+("\n"+expr if inner else "")
    public=retained.replace("mod storage;","mod storage {\n"+core+"\n}")+("\npub use storage::exercise;" if inner else "\n"+expr)
    return lib.replace("mod retained;","mod retained {\n"+public+"\n}")+"\nfn main()->Result<()>{exercise()}\n"
swap="std::mem::swap(&mut l.saved,&mut r.saved);"
case('control',inject(''))
case('whole_job',inject('std::mem::swap(&mut l,&mut r);'))
case('internal_builder_mix',inject(swap),"E0616")
case('internal_recombine',inject('').replace("let mut r=right.bind(a);","let mut r=BoundBlock::from_typed(right,x);"),"E0277")
case('internal_overlapping_loan',inject('let (_,mut xs)=l.builder(&mut f); let (_,mut ys)=r.builder(&mut f); std::mem::swap(&mut xs,&mut ys);'),"E0499")
case('inner_storage_mix_control',inject(swap,inner=True))
assert "Err(Unavailable)" in (work/"inner_storage_mix_control.txt").read_text()
assert "Ok(())" in (work/"whole_job.txt").read_text()
def opaque(name,change='',expect=None,needle=None):
    assert "// PLACE" in plain
    case("opaque_"+name,plain.replace("// PLACE",change),expect,needle)
opaque("control")
opaque("swap_jobs","std::mem::swap(&mut l,&mut r);")
opaque("swap_saved","std::mem::swap(&mut l.saved,&mut r.saved);","E0609")
opaque("visit_mix","let mut a=l(&mut f);let mut b=r(&mut f);std::mem::swap(&mut a.item.saved,&mut b.item.saved);let l=pack(a.item);let r=pack(b.item);","E0499")
opaque("later_mix","let a=l(&mut f);let old=a.item.saved;let l=pack(a.item);let mut b=r(&mut f);b.item.saved=old;let r=pack(b.item);","E0499")
opaque("reuse","let old=l(&mut f);old.finish();","E0382")
opaque("raw_edit_control","let a=l(&mut f);let old=a.item.saved.x.index;let l=pack(a.item);let mut b=r(&mut f);b.item.saved.x.index=old;let r=pack(b.item);",needle="sibling operand")
