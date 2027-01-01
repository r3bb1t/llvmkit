"""Layer disposable fault sites on the mixed SSA copy, never on a checkout."""
from pathlib import Path
import os
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "mixed"))
import lab
import exercise


def prepare(tmp):
    lab.prepare(tmp)
    lab.sync(tmp)
    src = tmp / "crates/llvmkit-ir/src"
    assert src.resolve().is_relative_to(tmp.resolve()) and src != lab.ROOT / "crates/llvmkit-ir/src"
    # Isolate all instrumentation, including the arming bit. Each case is a process.
    with (src / "module.rs").open("a") as out:
        out.write("""
static ARMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) fn arm_lab() { ARMED.store(true,std::sync::atomic::Ordering::SeqCst); }
pub(super) fn active_lab(phase:&str)->bool {
    ARMED.load(std::sync::atomic::Ordering::SeqCst)
        && std::env::var("FAULT").as_deref()==Ok(phase)
}
pub(super) fn cut_lab(phase:&str) {
    if active_lab(phase) {
        ARMED.store(false,std::sync::atomic::Ordering::SeqCst);
        std::panic::resume_unwind(Box::new("fault"));
    }
}
impl ModuleCore {
    pub(super) fn limit_lab(&self, phase:&str) {
        match phase {
            "revision" => self.edit_revision.set(u64::MAX),
            "claim" => self.next_ssa_builder_id.set(u64::MAX),
            _=>{}
        }
    }
}
""")
    lab.replace(src / "ssa_builder.rs", '#[path = "mixed.rs"]', '#[path = "experiment.rs"]')
    (src / "experiment.rs").write_text((src / "mixed.rs").read_text() + """
impl Session {
    pub fn inject(&self, phase:&str) {
        self.module.core_ref().limit_lab(phase);
        crate::module::arm_lab();
    }
    pub fn counts(&self)->(usize, usize) {
        let c=self.module.core_ref().context();
        (c.lab_types(), c.value_count())
    }
    pub fn aggregate(&mut self) {
        let mut k=self.module.layout_token();
        let c=k.module().core_ref().context();
        let (_,user)=k.constants().admit_user().unwrap();
        let i=c.int_type(32);
        let x=c.intern_constant_int(i,Box::new([83]));
        let _=user.intern_constant_aggregate(c.array_type(i,2),Box::new([x,x]));
    }
    pub fn leaf(&self) {
        let c=self.module.core_ref().context();
        let i=c.int_type(73);
        let _=c.intern_constant_int(i,Box::new([91,0]));
    }
}
impl Block<'_, '_, '_> {
    pub fn literal(&mut self) -> IrResult<()> {
        self.b.ins()?.int_add(40_i32,2_i32,"bad\\0unused")?;
        Ok(())
    }
    pub fn unnamed(&mut self) -> IrResult<()> {
        let a=self.current(self.argument())?;
        self.b.ins()?.int_add(a,77_i32,"")?;
        Ok(())
    }
}
""")
    with (src / "llvm_context.rs").open("a") as out:
        out.write("impl Context { pub(super) fn lab_types(&self)->usize { self.types.count() } }\n")
    lab.replace(src / "instr_types.rs", "count > MAX_USER_OPERANDS - fixed",
                'count > if matches!(self,Self::Phi) && crate::module::active_lab("phi") { 2 } else { MAX_USER_OPERANDS - fixed }')
    lab.replace(src / "value_symbol_table.rs", "let mask = u32::MAX;",
                'let mask = if crate::module::active_lab("names") { 1 } else { u32::MAX };')
    for unit, anchor, phase in [
        ("instruction", "let id = edit.push_value(build_instruction_value(ty, parent, kind, name));", "slot"),
        ("instruction", "edit.add_use(cell.slot(), ValueUse::Instruction(id));", "use"),
        ("ir_builder", "let id = push_instruction(edit, ty, Some(bb_id), kind, name);", "uses"),
        ("value_symbol_table", "let (slot, value) = insert(&edit, name.spelling.clone())?;", "link"),
        ("value_symbol_table", "self.bind(&edit, name.spelling, slot, name.suffix);", "name"),
        ("module/publication_authority", "self.0.verification_state.set(PassVerification::Required);", "completed"),
        ("llvm_context", ".push_front(ValueUse::Constant(user));", "constant-use"),
        ("llvm_context", "table.borrow_mut().insert(key, user);", "constant-key"),
    ]:
        lab.replace(src / (unit + ".rs"), anchor, anchor + ' crate::module::cut_lab("' + phase + '");')
    lab.replace(src / "llvm_context.rs", ".or_insert_with(append)",
                '.or_insert_with(|| { let v=append(); crate::module::cut_lab("leaf"); v })')
    enhance(src)


def enhance(src):
    # Compare against the late-only control within the very same binary.
    lab.replace(src / "instr_types.rs", 'crate::module::active_lab("phi")',
                '(crate::module::active_lab("phi") || crate::module::active_lab("early"))')
    ssa = src / "ssa_builder.rs"
    anchor = "        for &target in &targets {\n            self.require_predecessors(target)?;\n        }"
    lab.replace(ssa, anchor, anchor + """
        if crate::module::active_lab("early") {
            let mut deltas=std::collections::HashMap::<_,usize>::new();
            for &dst in &targets {
                if self.state.incomplete_phis.contains_key(&dst) {
                    *deltas.entry(dst).or_default()+=1;
                }
            }
            for (dst,n) in deltas {
                let used=self.state.preds.get(&dst).map_or(0, |p| p.len());
                crate::instr_types::HungOffOperands::Phi.require_room(used,n)?;
            }
        }""")
    anchor = "fn emit_operandless_phi(&mut self, var: VarIndex, block: ValueSlot) -> IrResult<ValueSlot> {"
    lab.replace(ssa, anchor, anchor + """
        if crate::module::active_lab("early") {
            let used=self.state.preds.get(&block).map_or(0, |p| p.len());
            crate::instr_types::HungOffOperands::Phi.require_room(used,0)?;
        }""")
    lab.replace(src / "instr_types.rs", 'crate::module::active_lab("early")',
                '(crate::module::active_lab("early") || crate::module::active_lab("closure"))')
    mark = 'fn terminate_prepared(&mut self,'
    lab.replace(ssa, mark, (HERE/"demand.rs").read_text() + "\n    " + mark)
    probe = '        if crate::module::active_lab("early") {'
    entry = probe + '\n            let mut deltas'
    lab.replace(ssa, entry, """        if crate::module::active_lab("closure") {
            self.check_demand(Some((self.current_block_id()?, &targets)), None)?;
        }
""" + entry)
    lab.replace(ssa, anchor, anchor + """
        if crate::module::active_lab("closure") {
            self.check_demand(None, Some((block, var)))?;
        }""")
    with (src / "experiment.rs").open("a") as out:
        out.write("""
impl Session {
    pub fn forget_edit(&mut self)->IrResult<()> {
        let k=self.module.layout_token();
        let authority=k.publication_authority();
        let armed=authority.begin_semantic_edit()?;
        std::mem::forget(armed);
        Ok(())
    }
}
""")


def build(tmp):
    labdir, env = lab.sync(tmp)
    dest = labdir / "examples/probe.rs"
    dest.write_bytes((HERE / "probe.rs").read_bytes())
    sp.run(["cargo", "+1.96.0", "build", "--locked", "--example", "probe", "--example", "client"],
           cwd=labdir, env=env, check=True)
    return tmp / "target/debug/examples/probe"

def probes(tmp):
    exe = build(tmp)
    env = dict(os.environ, PAIR_CUT="")
    env.pop("INDIRECT", None)
    indirect = sp.check_output([exe], env=dict(env, FAULT="early", INDIRECT="1"), timeout=20)
    lab.execute("transitive", indirect, [(x, x+10) for x in (1, 2, 9, 17)])
    for order, delta in [("edge", 10), ("read", 20)]:
        out = sp.check_output([exe], env=dict(env, FAULT="closure", ORDER=order), timeout=20)
        lab.execute("transitive " + order, out, [(x, x+delta) for x in (1, 2, 9, 17)])
    for phase in ("normal", "phi", "early", "forget", "claim", "revision", "names", "slot", "use", "uses", "link",
                  "name", "completed", "constant-use", "constant-key", "leaf"):
        result = sp.run([exe], env=dict(env, FAULT=phase),
                        capture_output=True, timeout=20)
        assert not result.returncode, (phase, result.stderr.decode()[-1500:])
        if phase == "early":
            labs = (1, 2, 9, 17)
            lab.execute("pending", result.stdout, [(x, x + int(x != 1)) for x in labs])
            lab.execute("new", result.stderr, [(x, x) for x in labs])
        elif phase == "phi":
            lab.execute(phase, result.stdout, [(x, 2*x) for x in (1, 2, 9, 17)])
        elif phase in ("normal", "completed", "names", "leaf"):
            lab.execute(phase, result.stdout, [(x, 3 * (x + 1)) for x in (1, 2, 9, 17)])
        else:
            assert not result.stdout
        print("passed", phase, flush=True)


def run(tmp):
    lab.tools()
    probes(tmp)
    exercise.run(tmp)
    sys.path.insert(0, str(lab.HERE))
    import checks
    checks.run(tmp)
    editor_check(tmp)


def editor_check(tmp):
    sys.path.insert(0, str(HERE.parent/"emission"))
    import editor
    consumer, env = lab.sync(tmp)
    os.environ["CARGO_TARGET_DIR"] = env["CARGO_TARGET_DIR"]

    def validate(needle, labels):
        assert {"int_add", "mul", "ret", "br", "switch", "resolve"} <= labels
        assert not {"begin_publication", "check_demand", "assign_raw", "publisher",
                    "group", "terminate_prepared", "forget_edit"} & labels

    def inspect():
        editor.inspect("probe", [
            ("hover", "let saved = b.retain(v)", "saved"),
            ("hover", "let mut b = f.block(entry, id)", "b ="),
            ("hover", "let result = b.unnamed()", "result"),
            ("hover", "let out = b.mul(x, 3)", "out"),
            ("completion", "let out = b.mul(x, 3)", "b."),
        ], validate)

    editor.run(consumer, inspect)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    with tempfile.TemporaryDirectory() as work:
        tmp = Path(work)
        prepare(tmp)
        run(tmp)
