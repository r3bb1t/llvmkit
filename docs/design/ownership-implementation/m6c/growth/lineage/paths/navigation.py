"""Reach the real production admission and storage paths over rust-analyzer."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "erasure"))
from symbols import IR, ROOT, editor, query


def inspect():
    for file, line, part, op in [
        ("ssa_builder", "pub struct SsaState<B:", "SsaState", "refs"),
        ("ssa_builder", "fn write_variable(", "write_variable", "refs"),
        ("ssa_builder", "pub fn def_int_var<W:", "def_int_var", "hover"),
        ("ssa_builder", "fn read_variable_in(&mut self", "read_variable_in", "refs"),
        ("ssa_builder", "fn admit_definition(&self, slot:", "admit_definition", "refs"),
        ("ssa_builder", "fn admit_target(", "admit_target", "refs"),
        ("ssa_builder", "fn terminate(&mut self, kind:", "terminate", "refs"),
        ("ir_builder/position", "fn cross_block_availability(", "cross_block_availability", "refs"),
        ("ir_builder/position", "DominatorTree::from_admitted(function).dominates_instruction_block",
         "dominates_instruction_block", "defn"),
        ("ir_builder/position", "pub fn available_value<K>", "available_value", "refs"),
        ("ir_builder", "pub fn br_call<Params>", "br_call", "refs"),
    ]:
        out = query(IR + file + ".rs", line, part, op)
        assert out, part
        if op == "hover":
            print(out["contents"]["value"][:300])
        else:
            print(part, op, len(out), sorted(set(
                (x.get("uri") or x["targetUri"]).split("/")[-1] for x in out))[:8], flush=True)


editor.run(ROOT, inspect)
