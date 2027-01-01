"""Trace production issuance and the experimental callers over LSP."""
from symbols import IR, ROOT, HERE, editor, query
import sys


def production():
    builder = "ir_builder.rs"
    for file, needle, name, mode in [
        (builder, "fn int_binop_outcome<W", "int_binop_outcome", "refs"),
        (builder, "fn append_int_at<W", "append_int_at", "refs"),
        (builder, "fn checked_folded_value(", "checked_folded_value", "refs"),
        (builder, "fn accept_folded_int<W", "accept_folded_int", "hover"),
        ("ir_builder/folder.rs", "pub trait IrBuilderFolder<'ctx", "IrBuilderFolder", "impl"),
        (builder, "let id = push_instruction(edit, ty, Some(bb_id), kind, name);", "push_instruction", "defn"),
        ("instruction.rs", "pub(crate) fn push_instruction(", "push_instruction", "refs"),
        ("instruction.rs", "pub(super) fn register_instruction_uses(", "register_instruction_uses", "refs"),
        ("instruction.rs", "fn visit_operand_cells<P>", "visit_operand_cells", "refs"),
        ("value_id.rs", "let ty = live_data(self.tag, slot, module)?.ty;\n        debug_assert!(\n            matches!(\n                module.type_data(ty),\n                TypeData::Integer", "live_data", "defn"),
    ]:
        result = query(IR + file, needle, name, mode)
        assert result, name
        if mode == "hover":
            print(name, result["contents"]["value"][:300], flush=True)
            continue
        names = {(item.get("uri") or item["targetUri"]).removeprefix(ROOT.as_uri() + "/")
                 for item in result}
        print(name, mode, len(result), sorted(names)[:5], flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 1:
        editor.run(ROOT, production)
    else:
        raise SystemExit("run without arguments")
