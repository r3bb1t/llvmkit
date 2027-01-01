"""Temporary integration against the approved retained-position baseline."""
from pathlib import Path
import os
import shutil
import subprocess as sp
import sys

HERE=Path(__file__).resolve().parent
ROOT=HERE.parents[4]
sys.path.insert(0,str(HERE.parent/"functions"))
from combined_check import prepare as graph
from replay_frontend import execute, tools


def replace(path,old,new):
    s=path.read_text()
    assert s.count(old)==1,old
    path.write_text(s.replace(old,new))


def prepare(tmp):
    graph(tmp)
    src=tmp/"crates/llvmkit-ir/src"
    lab=tmp/HERE.relative_to(ROOT)
    (lab/"src").mkdir(parents=True)
    (lab/"examples").mkdir()
    shutil.copy(HERE.parent/"functions/Cargo.toml",lab/"Cargo.toml")
    (lab/"src/lib.rs").write_text("pub use llvmkit_ir::ssa_builder::mixed::*;\n")
    replace(src.parent/"Cargo.toml","[dependencies]",'[dependencies]\ngenerativity = "=1.2.1"')
    sp.run(["cargo","+1.96.0","generate-lockfile","--offline"],cwd=lab,check=True)
    ir=src/"ir_builder.rs"
    bb=src/"basic_block.rs"
    ssa=src/"ssa_builder.rs"
    # Preserve the typed prefix only on automatic insertion. Keep the
    # existing manual head insertion path (including retirement) separate.
    replace(ir,"enum PhiPlacement {","enum PhiPlacement {\n    Automatic,")
    replace(ir,".make_phi_in_block(edit, block, ty)",
            ".make_phi_in_block_at(edit, block, ty, None, PhiPlacement::Automatic)")
    replace(ir,"PhiPlacement::AfterPhis => bb.insert_instruction_at_phi_head(edit, id),",
            """PhiPlacement::AfterPhis => bb.insert_instruction_at_phi_head(edit, id),
            PhiPlacement::Automatic => bb.insert_mixed_head(edit, id, true),""")
    start=bb.read_text().index("    pub(crate) fn insert_instruction_at_phi_head(")
    text=bb.read_text()
    signature=text[start:text.index("        let data = edit.block(self.id);",start)]
    inner=signature.replace("insert_instruction_at_phi_head","insert_mixed_head").replace(
        "id: ValueSlot,","id: ValueSlot,\n        automatic: bool,")
    replace(bb,signature+"        let data = edit.block(self.id);\n        data.retire_parameters(edit);",
            signature+"        self.insert_mixed_head(edit, id, false);\n    }\n"+inner+"""
        let data = edit.block(self.id);
        if !automatic { data.retire_parameters(edit); }""")
    # No edits or splice operations are exposed. A removed PHI outside
    # the declared prefix is a private automatic one in this grammar.
    replace(bb,"""        let affects_parameters = Self::alters_parameter_prefix(data, &list, instr, || {
            list.next(instr).is_some_and(|next| is_phi(edit, next))
        });""","""        let affects_parameters =
            Self::alters_parameter_prefix(data, &list, instr, || false);""")
    replace(bb,"    fn typed_parameter_count(&self)","    pub(super) fn typed_parameter_count(&self)")
    # Keep one existing linker and one reverse-use registration mechanism.
    replace(ssa,"    fn terminate(&mut self, kind: InstructionKindData) -> IrResult<()> {",
            """    fn terminate(&mut self, kind: InstructionKindData) -> IrResult<()> {
        self.terminate_prepared(mixed::Prepared::plain(kind))
    }
    fn terminate_prepared(&mut self, prepared: mixed::Prepared<'ctx>) -> IrResult<()> {
        let (kind,batch)=prepared.unpack();""")
    replace(ssa,"        let targets = crate::cfg::kind_successor_ids(&kind);",
            """        let targets = crate::cfg::kind_successor_ids(&kind);
        if matches!(&batch,mixed::Batch::Plain) {
            for &dst in &targets {
                crate::basic_block::require_no_block_parameters(self.module_ref(),dst)?;
            }
        }""")
    replace(ssa,"        cursor.link_ssa_terminator(&edit, kind);",
            """        batch.write(&edit, src);
        cursor.link_ssa_terminator(&edit, kind);""")
    with ssa.open("a") as out:
        out.write("\n"+(HERE.parent/"growth/lineage/paths/availability.rs").read_text())
        out.write('\n#[path = "mixed.rs"]\npub mod mixed;\n')
    with (src/"module.rs").open("a") as out:
        out.write("""
impl ModuleCore {
    pub(super) fn mixed_clock(&self) -> (u64, bool, u64, bool, String) {
        (self.edit_revision.get(), self.revision_observed.get(), self.next_ssa_builder_id.get(),
         matches!(self.verification_state.get(), PassVerification::Current(_)),
         format!("{:?}", self.context().last_constant_user()))
    }
}
""")


def sync(tmp):
    lab=tmp/HERE.relative_to(ROOT)
    for name,dest in [("mixed.rs",tmp/"crates/llvmkit-ir/src/mixed.rs"),
                      ("client.rs",lab/"examples/client.rs")]:
        if not dest.exists() or dest.read_bytes()!=(HERE/name).read_bytes():
            shutil.copy(HERE/name,dest)
    return lab,dict(os.environ,CARGO_TARGET_DIR=str(tmp/"target"))


def build(tmp):
    lab,env=sync(tmp)
    sp.run(["cargo","+1.96.0","build","--locked","--example","client"],
           cwd=lab,env=env,check=True)
    return tmp/"target/debug/examples/client"
