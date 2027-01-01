"""Production paths consulted for the position retention experiment."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "erasure"))
from symbols import IR, ROOT, editor, query


def inspect():
    for file, line, part, op in [
        ("ssa_builder","pub fn switch_to_block(&mut self, block:","switch_to_block","refs"),
        ("ssa_builder","self.cursor.position(block.id, self.folder.clone())","position","defn"),
        ("ssa_builder","fn read_variable_in(&mut self","read_variable_in","refs"),
        ("ssa_builder","fn emit_operandless_phi(&mut self","emit_operandless_phi","refs"),
        ("ssa_builder","fn try_remove_trivial_phi(","try_remove_trivial_phi","refs"),
        ("ssa_builder","handle.replace_and_erase_in(&edit, replacement);","replace_and_erase_in","defn"),
        ("ssa_builder","self.state.resolved.insert(phi, replacement);","resolved","hover"),
        ("ssa_builder","fn resolve(&mut self, mut v:","resolve","refs"),
        ("ssa_builder","fn require_predecessors(&mut self, slot:","require_predecessors","refs"),
        ("ir_builder","fn position_at_live_end<Params: BlockParams>","position_at_live_end","refs"),
        ("ir_builder","_ if at_phi_head => bb.insert_instruction_at_phi_head(edit, id)","insert_instruction_at_phi_head","defn"),
    ]:
        out = query(IR + file + ".rs", line, part, op)
        assert out, part
        if op == "hover":
            print(out["contents"]["value"][:300])
        else:
            print(part, op, len(out), sorted(set(
                (x.get("uri") or x["targetUri"]).split("/")[-1] for x in out))[:10], flush=True)


editor.run(ROOT, inspect)
