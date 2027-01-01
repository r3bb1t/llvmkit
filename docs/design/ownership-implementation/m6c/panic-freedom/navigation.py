"""Production rust-analyzer requests using the existing stdio transport."""
from pathlib import Path
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "erasure"))
from symbols import IR, ROOT, editor, query


def inspect():
    for unit, anchor, symbol, mode in [
        ("analysis/vector_utils", "pub fn create_replicated_mask(", "create_replicated_mask", "refs"),
        ("analysis/vector_utils", "pub fn create_interleave_mask(", "create_interleave_mask", "refs"),
        ("analysis/vector_utils", "Vec::with_capacity((vectorization_factor as usize).saturating_mul(vector_count as usize))", "with_capacity", "defn"),
        ("publication_cell", "self.0.borrow_mut()", "borrow_mut", "defn"),
        ("intrinsics", "const fn checked_intrinsic_id(raw: u32)", "checked_intrinsic_id", "refs"),
        ("module", "pub fn resolve<I>(self, id: I)", "resolve", "refs"),
        ("module", "pub fn resolve<I>(&'ctx self, id: I)", "resolve", "refs"),
        ("module", "pub fn try_view<I>(self, id: I)", "try_view", "refs"),
        ("module", "pub fn try_view<I>(&'ctx self, id: I)", "try_view", "refs"),
        ("module", "pub fn dynamic<N>(name: N)", "dynamic", "hover"),
        ("module", "id.resolve_checked(self.read_only_ref())", "resolve_checked", "defn"),
        ("value_id", "pub trait ViewIn<'ctx, B:", "ViewIn", "impl"),
        ("value_id", "fn live_data<B: ModuleBrand,", "live_data", "refs"),
        ("instruction", "register_instruction_uses(edit, id, &instruction.kind);", "register_instruction_uses", "defn"),
        ("llvm_context", "self.use_list_mut(value).push_front(edge)", "push_front", "defn"),
    ]:
        answer = query(IR + unit + ".rs", anchor, symbol, mode)
        assert answer, anchor
        if mode == "hover":
            print(symbol, answer["contents"]["value"][:225], flush=True)
        else:
            paths = [((a.get("uri") or a["targetUri"]).split("/")[-1]) for a in answer]
            print(anchor, mode, len(paths), sorted(set(paths))[:10], flush=True)


editor.run(ROOT, inspect)
