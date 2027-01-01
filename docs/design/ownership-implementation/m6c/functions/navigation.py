"""Production paths consulted for the multiple-body experiment."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "erasure"))
from symbols import IR, ROOT, editor, query


def inspect():
    source = (ROOT / IR / "ir_builder.rs").read_text()
    start = source.index("pub fn call<Ret, Params, A, Callee, Name>")
    call_site = source[start:source.index("self.publish_instruction(", start) + 25]
    for file, line, part, op in [
        ("module", "pub fn layout_token(&mut self)", "layout_token", "refs"),
        ("ssa_builder", "pub fn with_folder_for_function<C:", "with_folder_for_function", "refs"),
        ("ssa_builder", "if state.function != function.as_dyn().id()", "function", "hover"),
        ("ssa_builder", "declaration_scope: module.next_ssa_builder_id()?", "next_ssa_builder_id", "defn"),
        ("ir_builder", "pub fn call<Ret, Params, A, Callee, Name>", "call", "hover"),
        ("ir_builder", call_site, "publish_instruction", "defn"),
        ("module/publication_authority", "pub(crate) struct PublicationAuthority<'loan", "PublicationAuthority", "refs"),
        ("ir_builder", "pub fn br_call<Params>", "br_call", "refs"),
    ]:
        out = query(IR + file + ".rs", line, part, op)
        assert out, part
        if op == "hover":
            print(out["contents"]["value"][:300])
        else:
            print(part, op, len(out), sorted(set(
                (x.get("uri") or x["targetUri"]).split("/")[-1] for x in out))[:10], flush=True)


editor.run(ROOT, inspect)
