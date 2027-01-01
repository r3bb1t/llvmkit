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


def lab():
    editor.inspect("issuer_oracle", [
        ("hover", "let low = b.trunc", "low"),
        ("hover", "let returned = if", "returned"),
    ])
    editor.inspect("issuance/main", [
        ("hover", "let low = b.trunc", "low"),
        ("hover", "let small = b.trunc", "small"),
        ("hover", "let dynamic = repeat", "dynamic"),
        ("hover", "let vector = repeat", "vector"),
        ("hover", "let mask = Pair", "mask"),
        ("hover", "let all_runtime = repeat", "all_runtime"),
        ("hover", "let old = load.value", "old"),
        ("hover", "let field = selected", "field"),
        ("hover", "let saved = b.store", "saved"),
        ("hover", "let byte = w.resolve", "byte"),
    ])
    editor.inspect("issuance/fold", [
        ("hover", "let overflow = w.add_bytes", "overflow"),
        ("hover", "let reused = w.with_rule", "reused"),
        ("hover", "let two = w.resolve", "two"),
    ])
    editor.inspect("issuance/discovery", [
        ("hover", "let matched = b.double_at", "matched"),
        ("hover", "let first = a.int_add", "first"),
        ("hover", "let next = w.resolve", "next"),
    ])
    editor.inspect("issuance/origin", [
        ("hover", "(a, b) = chain", "a"),
    ])
    for name in ("main", "arena", "op", "fold", "discovery", "origin"):
        path = HERE / f"examples/issuance/{name}.rs"
        doc = dict(uri=path.as_uri())
        result = editor.call("textDocument/diagnostic", dict(textDocument=doc))
        errors = [item for item in result["items"] if item.get("severity") == 1]
        print(name, "native errors", [i["message"] for i in errors])
        assert not errors


if __name__ == "__main__":
    if len(sys.argv) == 1:
        editor.run(ROOT, production)
    elif sys.argv[1:] == ["lab"]:
        editor.run(HERE, lab)
    else:
        raise SystemExit("use no argument or lab")
