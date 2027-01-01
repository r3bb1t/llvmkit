"""Temporary graph authority experiment. Only the disposable workspace is edited."""
import os
import shutil
from pathlib import Path
import tempfile
from cases import HERE, check_tools, run, execute
from forward import copy_workspace


def prepare(tmp):
    lab = copy_workspace(tmp)
    src = tmp / "crates/llvmkit-ir/src"

    def change(file, edits):
        text = (src / file).read_text()
        for old, new, n in edits:
            assert text.count(old) == n, (file, old, text.count(old))
            text = text.replace(old, new)
        (src / file).write_text(text)

    change("basic_block.rs", [
        ("placement_observed: Cell<bool>,", """placement_observed: Cell<bool>,
    pub(super) incoming_closed: crate::publication_cell::PublicationCell<bool>,""", 1),
        ("placement_observed: Cell::new(false),", """placement_observed: Cell::new(false),
            incoming_closed: crate::publication_cell::PublicationCell::new(false),""", 1),
        ("fn block_data<'ctx, B: ModuleBrand>(", "pub(super) fn block_data<'ctx, B: ModuleBrand>(", 1),
    ])
    cell = "crate::basic_block::block_data(self.module_ref(), block_id).incoming_closed"
    change("ssa_builder.rs", [
        ("    sealed: SlotSet<ValueSlot>,\n", "", 1),
        ("            sealed: SlotSet::default(),\n", "", 1),
        ("            self.state.sealed.insert(block_id);",
         f"            {cell}.set(&edit, true);", 1),
        ("        self.require_predecessors(block_id)?;\n        let mut pending =",
         f"""        self.require_predecessors(block_id)?;
        if !{cell}.get() {{
            let edit = self.cursor.publication_authority()
                .begin_publication(Some(&self.writer_revision))?;
            {cell}.set(&edit, true);
            edit.complete();
        }}
        let mut pending =""", 1),
        ("        self.state.sealed.insert(block_id);\n", "", 1),
        *[(f"self.state.sealed.contains(&{slot})", cell.replace("block_id", slot) + ".get()", n)
          for slot, n in [("block_id", 2), ("dest_id", 1), ("block", 2)]],
        *[(f"b.state.sealed.contains(&{slot})", cell.replace("block_id", slot).replace("self.", "b.") + ".get()", 1)
          for slot in ("entry_id", "second_id")],
        ("fn block_name<'ctx,", "pub(super) fn block_name<'ctx,", 1),
    ])
    with (src / "basic_block.rs").open("a") as out:
        out.write("""
pub(super) fn admit_lab_edge<'ctx, B: ModuleBrand>(
    m: ModuleRef<'ctx, B>, target: ValueSlot,
) -> IrResult<()> {
    if block_data(m, target).incoming_closed.get() {
        return Err(IrError::SsaBranchToSealedBlock {
            block: crate::ssa_builder::block_name(m, target),
        });
    }
    Ok(())
}
""")
    for file, module in [("ir_builder.rs", "module_ref"), ("instructions.rs", "self.module")]:
        args = f"({module}, target.slot_trusting_same_module())?;"
        change(file, [("require_no_block_parameters" + args,
                      "crate::basic_block::admit_lab_edge" + args + "\n        require_no_block_parameters" + args, 1)])

    # Query the same authority with optional private simplification history.
    with (src / "ssa_builder.rs").open("a") as out:
        out.write("\n" + (HERE / "probe.rs").read_text())
    shutil.copy(HERE / "direct.rs", lab / "src/history.rs")
    return lab


def experiment(tmp):
    lab = prepare(tmp)
    env = dict(os.environ, CARGO_TARGET_DIR=str(tmp / "target"), CARGO_INCREMENTAL="0")
    for kind in ("stale", "plain", "case"):
        ir, _ = run("authority", kind)
        execute("original " + kind, ir, [(1, 42), (2, 42)])
        gated, _ = run("authority", kind, "graph", cwd=lab, env=env)
        execute("refused " + kind, gated, [(1, 42), (2, 43)])
    for mode, value in [("fork", 42), ("current", 43)]:
        ir, _ = run("binding", mode)
        gated, _ = run("binding", mode, cwd=lab, env=env)
        assert gated == ir
        execute("binding " + mode, gated, [(1, value), (2, value)])
    for name, mode in [("nested", "late"), ("receipt", "equal"), ("receipt", "distinct"),
                       ("cascade", "equal"), ("cascade", "distinct"), ("refusal", "")]:
        plain, _ = run(name, mode)
        combined, log = run(name, mode, cwd=lab, env=env)
        assert plain == combined
        if name == "receipt":
            assert "variables 1" in log
            execute("combined " + mode, combined, [(1, 86), (2, 87 if mode == "equal" else 89)])
        if name == "refusal":
            assert "completion refused" in log
        print(name, mode, "same IR")


if __name__ == "__main__":
    check_tools()
    with tempfile.TemporaryDirectory() as work:
        experiment(Path(work))
