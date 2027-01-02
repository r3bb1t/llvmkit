"""Specialize real operations in a disposable copy. This copy is a closed experiment only."""
from pathlib import Path
import os,subprocess as sp,sys,shutil
P=Path(os.environ['P'])
U=Path(os.environ['U'])
R=Path.cwd().parents[4]
dst=U/'proof'
path=dst/Path.cwd().relative_to(R)
src=dst/'crates/llvmkit-ir/src'
def one(file,a,b):
    s=file.read_text()
    assert s.count(a)==1,(a,s.count(a))
    file.write_text(s.replace(a,b))
def prepare():
    # Prior all source is reproducible with pass-lab/overlay.py all
    shutil.copytree(P/'all',dst,ignore=shutil.ignore_patterns('target','docs','.git'))
    module=src/'module.rs'
    a='verification_state: Cell<PassVerification>,'
    one(module,a,a+'\n    lab_counts: Cell<[usize;4]>,')
    a='verification_state: Cell::new(PassVerification::Required),'
    one(module,a,a+'\n            lab_counts: Cell::new([0;4]),')
    module.write_text(module.read_text()+"""
impl ModuleCore {
    pub(crate) fn lab_tick(&self, n:usize) {
        let mut c=self.lab_counts.get();
        if let Some(i)=c.get_mut(n){*i=i.saturating_add(1);}
        self.lab_counts.set(c);
    }
}
impl<'a,B:ModuleBrand+'a> ModuleView<'a,B>{
    #[doc(hidden)]
    pub fn experiment_counts(self)->[usize;4]{self.core.lab_counts.get()}
    pub(crate) fn paid(self, kind:usize) {
        self.core.lab_tick(kind);
        self.restore_verified_for_pass();
    }
}
""")
    v=src/'verifier.rs'
    a='Verifier::<DynBrand>::new(ModuleView::new(module)).run()'
    one(v,a,'module.lab_tick(0);'+a)
    a='self.visit_function(f)?;'
    one(v,a,'self.module.lab_tick(1);'+a)
    # No pass names or pass preservation declarations in the proof.
    f=src/'pass_context.rs'
    s=f.read_text()
    i=s.index('    pub fn erase<C2: Capability>')
    j=s.index('    /// Capture every non-terminator',i)
    t=s[i:j]
    a='let id = self.admit_instruction(&target.as_view())?;'
    assert t.count(a)==2
    t=t.replace(a,a+"""
        let closed=self.module().verified_for_pass()
          && matches!(target.as_view().opcode(),Opcode::Add|Opcode::Sub|Opcode::Mul)
          && target.to_erased().stored_use_count()==0;""")
    for x in ('Ok(())','Ok(true)'):
        a='edit.complete();\n        '+x
        assert t.count(a)==1
        t=t.replace(a,'edit.complete();\n        if closed {self.module().paid(2);}\n        '+x)
    f.write_text(s[:i]+t+s[j:])
    a='// Capture the former users only when a worklist is active'
    one(f,a,"""let closed=self.module().verified_for_pass()
          && matches!(view.opcode(),Opcode::Add|Opcode::Sub|Opcode::Mul)
          && matches!(&replacement.data().kind,ValueKindData::Constant(crate::constant::ConstantData::Int(_)))
          && view.as_erased().stored_users().all(|u|matches!(u.opcode(),Opcode::Add|Opcode::Sub|Opcode::Mul|Opcode::Ret));
        """+a)
    a='if let Some(wl) = self.worklist.as_mut() {\n            for user_id in users {'
    one(f,a,'if closed {self.module().paid(3);}\n        '+a)
    path.mkdir(parents=True)
    (path.parent/'performance-lab/src').mkdir(parents=True)
    shutil.copy2('../performance-lab/src/timer.rs',path.parent/'performance-lab/src/timer.rs')
    for f in ['Cargo.toml','Cargo.lock','bench.rs']:shutil.copy2('../pass-lab/'+f,path/f)
    # This binary owns the entire pipeline and accepts only this grammar.
    # No external callbacks. The original verified token transition stays in place.
    driver=path/'bench.rs'
    one(driver,'    let t3 = tick();',"""    let t3 = tick();
    assert!(matches!(task,"pipe"|"static"|"dce"|"simp") && reps==1);
    let valid=std::str::from_utf8(&text).unwrap();
    // Disallow metadata, special calls, escaping names, address-taken blocks
    // and syntax outside ordinary numeric/call fixtures.
    assert!(!valid.contains(['!','#','"',';','\\\\']) && !valid.contains("llvm."));
    assert!(valid.split_whitespace().all(|w|w.starts_with(['%','@','-',',','{','}',']','[','('])
      || w.ends_with(':') || w.as_bytes().first().is_some_and(|c|c.is_ascii_digit())
      || matches!(w,"define"|"i64"|"i1"|"="|"add"|"sub"|"mul"|"xor"|"ret"|"call"|"br"|"label"|"phi"|"icmp"|"eq"|"load"|"global"|"ptr"|"align")));
    let entry_counts=m.as_view().experiment_counts();
""")
    one(driver,'    let t4 = tick();',"""    let t4 = tick();
    let exit_counts=m.as_view().experiment_counts();
    if out.is_some(){eprintln!("{entry_counts:?} {exit_counts:?}");}
    // Always force the independent full output audit as a separate phase.
    let m=m.verify()?.unverify();""")
def build():
    sp.run(['cargo','build','--profile','native','--locked','-j2'],cwd=path,check=True,env=dict(os.environ,RUSTFLAGS='-Ctarget-cpu=native'))
    shutil.copy2(P.parent/'cargo/native/passlab',P/'carry-native')
if __name__=='__main__':
    for op in sys.argv[1:]:globals()[op]()
