"""Run in the unmodified workspace. Use real rust-analyzer requests."""
from pathlib import Path
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "erasure"))
from symbols import IR, ROOT, editor, query


def inspect():
    for unit, anchor, name, method in [
        ("module/publication_authority", "owner.require_publishable()?;", "require_publishable", "defn"),
        ("module/publication_authority", "let current = owner.edit_revision.get();", "edit_revision", "hover"),
        ("module/publication_authority", "pub(crate) fn complete(self)", "complete", "refs"),
        ("ir_builder", "fn append_admitted_value(", "append_admitted_value", "refs"),
        ("ir_builder", "return function.data().symbol_table.insert_local_name(", "insert_local_name", "defn"),
        ("llvm_context", "fn intern_constant_int(&self", "intern_constant_int", "refs"),
        ("module", "pub(super) fn next_ssa_builder_id(&self)", "next_ssa_builder_id", "refs"),
    ]:
        answer = query(IR + unit + ".rs", anchor, name, method)
        assert answer, name
        if method == "hover":
            print(name, answer["contents"]["value"][:170], flush=True)
        else:
            paths = [(a.get("uri") or a["targetUri"]).split("/")[-1] for a in answer]
            print(name, method, len(paths), sorted(set(paths)), flush=True)


editor.run(ROOT, inspect)
