"""Specialize the established argument fact in an isolated copy. No public changes."""
from edit import *
import shutil
def fork():
    dst=P/'proof'
    dst.mkdir(exist_ok=True)
    for f in ['Cargo.toml','Cargo.lock']:shutil.copy2(R/f,dst/f)
    for f in ['crates','llvmkit']:shutil.copytree(R/f,dst/f,ignore=shutil.ignore_patterns('target','.git'))
    p=dst/'crates/llvmkit-ir/src/pass_context.rs'
    old='if !DominatorTree::from_admitted(function).dominates_use(replacement, current) {'
    text=p.read_text()
    assert text.count(old)==1
    p.write_text(text.replace(old,"""// Only an ordinary scalar/vector add and an actual argument of this function.
        // Admission above has already checked the target, role, owner and type.
        let argument_site = user.opcode() == Opcode::Add
            && matches!(&replacement.data().kind, ValueKindData::Argument{parent_fn,..} if *parent_fn == owner)
            && current.user().id() == user.to_erased().id()
            && matches!(current.role(), OperandRole::Left | OperandRole::Right)
            && user.placed().is_some_and(|p| p.admit(module).is_ok_and(|(id,block)|
                id==user_slot && function.data().basic_blocks.borrow().contains(block)));
        if !argument_site && !DominatorTree::from_admitted(function).dominates_use(replacement, current) {"""))
    path=dst/Path.cwd().relative_to(R)
    path.mkdir(parents=True)
    (path.parent/'performance-lab/src').mkdir(parents=True)
    shutil.copy2('../performance-lab/src/timer.rs',path.parent/'performance-lab/src/timer.rs')
    for f in ['Cargo.toml','Cargo.lock']:shutil.copy2(f,path/f)
    (path/'bench.rs').write_text(sources())
def compile():
    path=P/'proof'/Path.cwd().relative_to(R)
    sp.run(['cargo','build','--release','--locked','-j2'],cwd=path,check=True)
    shutil.copy2(W/'cargo/release/passlab',P/'proof-edits')
def check():
    for k in ['one','each','rauw','refuse','split','insert','meta']:
        for n in [16,256]:
            files=[]
            for kind in ['kit','proof']:
                f=P/(kind+'probe.ll')
                p=sp.run([P/(kind+'-edits'),f],input=f'{k} {n} 1 0\n',text=True,capture_output=True,check=True)
                files.append([f.read_bytes(),p.stdout.split()[:2],p.stderr])
            assert files[0]==files[1],(k,n)
            print(k,n,files[0][1],'byte-identical')
def compare():
    cases=[]
    more('one each refuse',[16,256],1,14,to=cases)
    more('one each rauw',[1024],1,4,to=cases)
    measure('proof','kit-edits','proof-edits',cases)
if __name__=='__main__':
 for name in sys.argv[1:]:globals()[name]()
