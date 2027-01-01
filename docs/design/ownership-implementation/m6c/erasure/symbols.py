"""Use the M6C stdio client with the production workspace, or the local ra CLI."""
import json
from collections import Counter
from pathlib import Path
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
sys.path.insert(0, str(HERE.parent / "emission"))
import editor

IR = "crates/llvmkit-ir/src/"
DCE = "crates/llvmkit-transforms/src/scalar/dce.rs"
FACTORIAL = "crates/llvmkit-ir/examples/factorial/src/main.rs"
CLI = "--cli" in sys.argv


def query(file, needle, part, kind):
    path = ROOT / file
    text = path.read_text()
    assert text.count(needle) == 1, needle
    before = text[:text.index(needle) + needle.index(part)]
    line = before.count("\n")
    col = len(before.split("\n")[-1].encode("utf-16-le")) // 2
    if CLI:
        return json.loads(sp.check_output(["ra", "--json", kind, file,
                                          str(line+1), str(col+1)], cwd=ROOT))
    method = dict(refs="references", impl="implementation", defn="definition", hover="hover")[kind]
    args = dict(textDocument=dict(uri=path.as_uri()), position=dict(line=line, character=col))
    if kind == "refs":
        args["context"] = dict(includeDeclaration=False)
    return editor.call("textDocument/" + method, args)


def probes():
    for name, file, needle in [
        ("Value", "value.rs", "pub struct Value<'ctx"),
        ("ValueId", "lib.rs", "VaArgInstId, ValueId, VectorValueId"),
        ("IsValue", "value.rs", "pub trait IsValue<'ctx"),
        ("IntoErasedValue", "value.rs", "pub trait IntoErasedValue<'ctx"),
        ("as_erased", "value.rs", "fn as_erased(self) -> Value<'ctx, B, Self::Capability>;"),
        ("as_value_id", "value_id.rs", "pub fn as_value_id(self)"),
        ("erased_operand", "use.rs", "pub fn erased_operand(self)"),
        ("ValueSlot", "value.rs", "struct ValueSlot("),
        ("Type", "type.rs", "pub struct Type<'ctx"),
    ]:
        for k in (["refs", "impl"] if name in ("IsValue", "IntoErasedValue") else ["refs"]):
            locations = query(IR + file, needle, name, k)
            counts = Counter()
            for loc in locations:
                key = loc.get("uri") or loc["targetUri"]
                path = key.removeprefix(ROOT.as_uri() + "/")
                counts["/".join(path.split("/")[:3])] += 1
            print(name, k, len(locations), dict(sorted(counts.items())), flush=True)
    for file, needle, part in [
        (DCE, "occurrence.erased_operand()", "erased_operand"),
        (DCE, "let mut pending = Vec", "pending"),
        (DCE, "let mut queued = HashSet", "queued"),
        (FACTORIAL, "n.as_erased()]", "as_erased"),
        (IR+"lib.rs", "VaArgInstId, ValueId, VectorValueId", "ValueId"),
    ]:
        for kind in ("def" if CLI else "defn", "hover"):
            result = query(file, needle, part, kind)
            if kind == "hover":
                result = result["contents"]["value"].split("\n")[:8]
            print(part, kind, str(result).replace(ROOT.as_uri(), "")[:300])


if __name__ == "__main__":
    if CLI:
        probes()
    else:
        editor.run(ROOT, probes)
