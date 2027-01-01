"""Definition, usage and type probes against the production workspace."""
from pathlib import Path
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "erasure"))
from symbols import IR, ROOT, editor, query


def production():
    for path, anchor, token, action in [
        ("ssa_builder.rs", "pub fn seal_block(&mut self", "seal_block", "refs"),
        ("ssa_builder.rs", "self.add_phi_operands(var, phi, block_id)", "add_phi_operands", "defn"),
        ("ssa_builder.rs", "fn try_remove_trivial_phi(", "try_remove_trivial_phi", "refs"),
        ("ssa_builder.rs", "fn admit_target(", "admit_target", "refs"),
        ("ssa_builder.rs", "pub fn ins(", "ins", "hover"),
        ("ssa_builder.rs", "fn require_predecessors(", "require_predecessors", "refs"),
        ("ir_builder/position.rs", "fn admit_fold_availability(", "admit_fold_availability", "refs"),
        ("ir_builder.rs", "fn int_binop_outcome<W", "int_binop_outcome", "hover"),
        ("ir_builder/folder.rs", "pub trait IrBuilderFolder<'ctx", "IrBuilderFolder", "impl"),
    ]:
        answer = query(IR + path, anchor, token, action)
        assert answer, token
        if action == "hover":
            print(token, answer["contents"]["value"][:420])
        else:
            print(token, action, len(answer), sorted({
                (x.get("uri") or x["targetUri"]).split("/")[-1] for x in answer
            })[:8], flush=True)


editor.run(ROOT, production)
