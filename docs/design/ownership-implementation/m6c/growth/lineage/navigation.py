"""Production navigation for the definition boundary. From lineage/."""
from pathlib import Path
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "erasure"))
from symbols import IR, ROOT, editor, query


def trace():
    for needle, name, kind in [
        ("pub struct SsaState<B:", "SsaState", "refs"),
        ("pub fn use_int_var<W:", "use_int_var", "refs"),
        ("pub fn def_int_var<W:", "def_int_var", "hover"),
        ("fn read_variable_in(&mut self", "read_variable_in", "refs"),
        ("fn resolve(&mut self, mut v:", "resolve", "refs"),
        ("self.try_remove_trivial_phi(phi, Some(incoming))", "try_remove_trivial_phi", "defn"),
        ("handle.replace_and_erase_in(&edit, replacement)", "replace_and_erase_in", "defn"),
        ("fn admit_target(", "admit_target", "refs"),
        ("fn require_predecessors(", "require_predecessors", "refs"),
        ("fn complete_block(", "complete_block", "refs"),
    ]:
        out = query(IR + "ssa_builder.rs", needle, name, kind)
        assert out, name
        if kind == "hover":
            print(out["contents"]["value"][:370])
        else:
            print(name, kind, len(out), sorted(set(
                (x.get("uri") or x["targetUri"]).split("/")[-1] for x in out))[:8], flush=True)


def all_routes():
    trace()
    for file, needle, name, kind in [
        ("ir_builder.rs", "fn plain_edge_target<T>(", "plain_edge_target", "refs"),
        ("ir_builder.rs", "fn admit_edge<'args>(", "admit_edge", "refs"),
        ("instructions.rs", "fn push_case_checked<R, Target>(", "push_case_checked", "refs"),
        ("instructions.rs", "require_no_block_parameters(self.module, target.slot_trusting_same_module())",
         "require_no_block_parameters", "defn"),
        ("ssa_builder.rs", "declaration_scope: module.next_ssa_builder_id()", "next_ssa_builder_id", "defn"),
        ("ssa_builder.rs", "fn admit_definition(&self, slot: ValueSlot)", "admit_definition", "refs"),
    ]:
        out = query(IR + file, needle, name, kind)
        assert out, name
        print(name, kind, len(out), sorted(set(
            (x.get("uri") or x["targetUri"]).split("/")[-1] for x in out)), flush=True)


editor.run(ROOT, all_routes)
