"""Only the disposable workspace gets the probe modules and counters."""
from pathlib import Path
import os
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
sys.path.insert(0,str(HERE.parent/"functions"))
from replay_frontend import tools, execute
from combined_check import prepare as graph, fault
from measure import probe


def second_cut(tmp):
    fault(tmp/"crates/llvmkit-ir/src/ssa_builder.rs",
          "handle.replace_and_erase_in(&edit, replacement);","winner",
          "!self.state.resolved.is_empty()")


def prepare(tmp):
    graph(tmp)
    second_cut(tmp)
    lab = tmp/HERE.relative_to(ROOT)
    src = tmp/"crates/llvmkit-ir/src"
    (lab/"src").mkdir(parents=True)
    (lab/"examples").mkdir()
    shutil.copy(HERE.parent/"functions/Cargo.toml",lab/"Cargo.toml")
    (lab/"src/lib.rs").write_text("pub use llvmkit_ir::ssa_builder::positions::*;\n")
    dep = src.parent/"Cargo.toml"
    s = dep.read_text()
    assert s.count("[dependencies]")==1
    dep.write_text(s.replace("[dependencies]",'[dependencies]\ngenerativity = "=1.2.1"'))
    sp.run(["cargo","+1.96.0","generate-lockfile","--offline"],cwd=lab,check=True)
    ssa = src/"ssa_builder.rs"
    ir = src/"ir_builder.rs"
    # Same private cursor representation as SsaCursor::position. The caller
    # supplies a checked label with the same exclusive layout loan.
    text = ir.read_text()
    begin = text.index("    pub(super) fn position(&mut self, block: BlockId")
    end = text.index("    /// A custom folder",begin)
    resume = text[begin:end]
    resume = resume.replace("fn position(&mut self, block: BlockId<R, B>",
                            "fn lab_resume(&mut self, block: crate::BasicBlockLabel<'ctx, R, B>")
    resume = resume.replace("let next = IrBuilder::with_folder(self.layout, folder).position_at_end_dyn(block)?;",
        """self.module().core_ref().require_coherent()?;
        // Same-module block: private fixed end under the original exclusive root, no other terminator.
        let next = IrBuilder::with_folder(self.layout, folder).position_at_end_trusting_same_module(block.to_block());""")
    assert "lab_resume" in resume and "trusting_same_module" in resume
    ir.write_text(text[:end]+resume+text[end:])
    with ssa.open("a") as out:
        out.write('\n#[path = "positions.rs"]\npub mod positions;\n')
    with (src/"module.rs").open("a") as out:
        out.write("""
impl ModuleCore {
    pub(super) fn lab_stamp(&self) -> (u64, bool, u64, bool, String) {
        (self.edit_revision.get(), self.revision_observed.get(), self.next_ssa_builder_id.get(),
         matches!(self.verification_state.get(), PassVerification::Current(_)),
         format!("{:?}", self.context().last_constant_user()))
    }
}
""")
    for path, needle, marker in [
        (ssa,"let function = function.admitted_at(module.capability_ref())?;", "function"),
        (ssa,"if block.owner != self.state.id {", "label"),
        (ssa,"if !crate::cfg::predecessors_match(block.to_erased(), recorded) {","pred"),
        (ssa,"self.state.created_phis.insert(phi);","phi"),
        (ssa,"self.state.resolved.insert(phi, replacement);","retire"),
        (ir,"let label = block.resolve_checked(module_ref)?;","position"),
        (ir,"let payload = PreparedCall::plain_typed(\n            f.slot_trusting_same_module(),","call"),
        (src/"module/publication_authority.rs","owner.require_publishable()?;","publish"),
    ]:
        probe(path,needle,marker)


def sync(tmp):
    lab = tmp/HERE.relative_to(ROOT)
    src = tmp/"crates/llvmkit-ir/src"
    for src_file, dest in [(HERE/"positions.rs",src/"positions.rs"),
                           (HERE/"client.rs",lab/"examples/client.rs")]:
        if not dest.exists() or src_file.read_bytes()!=dest.read_bytes():
            shutil.copy(src_file,dest)
    return lab, dict(os.environ,CARGO_TARGET_DIR=str(tmp/"target"))


def build(tmp):
    lab,env=sync(tmp)
    sp.run(["cargo","+1.96.0","build","--locked","--example","client"],
           cwd=lab,env=env,check=True)
    return tmp/"target/debug/examples/client"
