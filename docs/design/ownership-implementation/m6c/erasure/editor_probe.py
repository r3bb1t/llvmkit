"""LSP checks on ordinary clients, including an unsaved forbidden projection."""
from pathlib import Path
import sys
sys.dont_write_bytecode = True
here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / "emission"))
import editor


def methods(needle, labels):
    assert {"role", "user", "resolved_key", "definition", "instruction_users"} <= labels
    assert labels.isdisjoint({"erased_operand", "operand_id", "to_erased", "as_erased"})


def run():
    editor.inspect("graph", [
        ("hover", "let lhs = uses", "lhs"),
        ("completion", "lhs.role(), rhs", "lhs."),
        ("hover", "let queue = candidates", "queue"),
        ("hover", "let sum = b.int_add", "sum"),
        ("hover", "let phi = body", "phi"),
    ], methods)
    editor.inspect("registers", [
        ("hover", "let low = b.trunc", "low"),
        ("hover", "let (sum, flag) = add", "sum"),
        ("hover", "let (word, zero) = match", "word"),
        ("hover", "let (word, zero) = match", "zero"),
        ("hover", "let chosen = b.select", "chosen"),
    ])
    editor.inspect("bytes", [
        ("hover", "let shifted = if", "shifted"),
        ("hover", "let byte = if", "byte"),
        ("hover", "let byte = cell.read", "byte"),
    ])
    editor.inspect("shapes", [
        ("hover", "let four = fixed_n", "four"),
        ("hover", "let addresses = scalable", "addresses"),
        ("hover", "let fixed_input = fixed", "fixed_input"),
        ("hover", "let scalable_input = scalable", "scalable_input"),
        ("hover", "let sum = operands.add", "sum"),
        ("hover", "let first = sum.first", "first"),
    ])
    editor.inspect("roles", [
        ("hover", "let arg = parameter", "arg"),
        ("hover", "let ret = returns", "ret"),
    ])
    editor.inspect("casts", [
        ("hover", "let small = checked_trunc", "small"),
        ("hover", "let exact = static_trunc", "exact"),
        ("hover", "let single = to_single", "single"),
        ("hover", "let _known = b.fp_to_ui", "_known"),
        ("hover", "let changed = change_space", "changed"),
    ])
    editor.inspect("retain", [
        ("hover", "let low = Exact::trunc", "low"),
        ("hover", "let folded = Exact::trunc", "folded"),
        ("hover", "let next = repeat", "next"),
        ("hover", "let same = next.equal", "same"),
    ])
    editor.inspect("frontend", [
        ("hover", "let factors = b.retain_pair", "factors"),
        ("hover", "let old = b.admit", "old"),
        ("hover", "let product = recurrence", "product"),
        ("hover", "let next = recurrence", "next"),
    ])
    path = here / "examples/graph.rs"
    doc = dict(uri=path.as_uri())
    text = path.read_text()
    for version, source in enumerate([text, text.replace("let rhs = uses.next()", "let _ = lhs.erased_operand(); let rhs = uses.next()")], 2):
        editor.send(method="textDocument/didChange", params=dict(
            textDocument=dict(**doc, version=version), contentChanges=[dict(text=source)]))
        result = editor.call("textDocument/diagnostic", dict(textDocument=doc))
        errors = [i for i in result["items"] if i.get("severity") == 1]
        print("editor errors", [(i.get("code"), i["message"]) for i in errors])
        if version == 2:
            assert not errors
        else:
            print("native diagnostics", [(i.get("code"), i["message"]) for i in result["items"]])


editor.run(here, run)
