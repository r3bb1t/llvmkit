"""Run production or downstream queries from the erasure lab."""
from symbols import IR, ROOT, HERE, editor, query
import sys


def production():
    for file, needle, name, kind in [
        ("instruction.rs", "pub(super) enum InstructionKindData", "InstructionKindData", "refs"),
        ("instruction.rs", "pub fn classify(&self) -> Classified<'ctx, B, C>", "classify", "refs"),
        ("instruction.rs", "fn visit_operand_cells<P>", "visit_operand_cells", "refs"),
        ("instruction.rs", "fn block_operand_ids(&self)", "block_operand_ids", "refs"),
        ("ir_builder.rs", "pub fn int_add<W, Lhs, Rhs, Name>", "int_add", "refs"),
        ("ir_builder.rs", "fn int_binop_outcome<W", "int_binop_outcome", "hover"),
        ("ir_builder/folder.rs", "pub trait IrBuilderFolder<'ctx", "IrBuilderFolder", "impl"),
        ("instructions.rs", "pub fn cast_is_valid<'ctx", "cast_is_valid", "refs"),
        ("verifier.rs", "fn check_int_binary(", "check_int_binary", "refs"),
        ("verifier.rs", "fn check_cast(", "check_cast", "refs"),
    ]:
        result = query(IR + file, needle, name, kind)
        assert result, name
        if kind == "hover":
            print(name, result["contents"]["value"][:430], flush=True)
        else:
            paths = {(x.get("uri") or x["targetUri"]).removeprefix(ROOT.as_uri()+"/")
                     for x in result}
            print(name, kind, len(result), len(paths), sorted(paths)[:4], flush=True)


def lab():
    editor.inspect("exact_rules", [
        ("hover", "let cut = b.trunc", "cut"),
        ("hover", "let sum = steps", "sum"),
        ("hover", "let small = steps", "small"),
        ("hover", "let status = combined", "status"),
    ])
    doc = dict(uri=(HERE / "examples/exact_rules.rs").as_uri())
    items = editor.call("textDocument/diagnostic", dict(textDocument=doc))["items"]
    assert not [item for item in items if item.get("severity") == 1], items


if __name__ == "__main__":
    if sys.argv[1:] == ["lab"]:
        editor.run(HERE, lab)
    else:
        editor.run(ROOT, production)
