"""List structural signature mentions. Pass one Rust 1.96 rustdoc JSON file."""
from collections import Counter
from pathlib import Path
import json
import sys

doc = json.loads(Path(sys.argv[1]).read_text())
assert not doc["includes_private"]
local = {i["id"]: i for i in doc["index"].values() if i["crate_id"] == 0}
targets = {i["id"]: i["name"] for i in local.values()
           if i["name"] in ("Value", "ValueId", "IsValue", "IntoErasedValue", "Type")
           and i["inner"].keys() & {"struct", "trait"}}
if not targets:
    dep = next(int(k) for k,v in doc["external_crates"].items() if v["name"] == "llvmkit_ir")
    targets = {int(key): data["path"][-1] for key,data in doc["paths"].items()
               if data["crate_id"] == dep and data["kind"] in ("struct","trait") and
               data["path"][-1] in {"Value","ValueId","IsValue","IntoErasedValue","Type"}}
else:
    assert len(targets) == 5, targets
print("resolved targets", sorted(targets.values()), file=sys.stderr)


def paths(data):
    if isinstance(data, list):
        for child in data:
            yield from paths(child)
    if isinstance(data, dict):
        if "path" in data and data.get("id") in targets:
            yield targets[data["id"]]
        for child in data.values():
            yield from paths(child)


def label(path):
    return path["path"] if path else ""


def describe(item):
    form, body = next(iter(item["inner"].items()))
    if form == "impl":
        owner = label(body["for"].get("resolved_path")) or str(body["for"])[:60]
        trait = label(body["trait"])
        return (trait + " for " if trait else "") + owner
    return item["name"] or form


parent = {}
for i in local.values():
    form, body = next(iter(i["inner"].items()))
    if form in ("impl", "trait", "enum"):
        for n in body.get("items", body.get("variants", [])):
            parent[n] = describe(i)
rows = []
for index, item in local.items():
    form, body = next(iter(item["inner"].items()))
    if form == "impl" and (body["is_synthetic"] or body["blanket_impl"] is not None):
        continue
    if not item["span"]:
        continue
    contexts = {"other": body}
    if form == "function":
        contexts = {"input": body["sig"]["inputs"], "output": body["sig"]["output"],
                    "bounds": body["generics"]}
    elif form == "impl":
        contexts = {"self": body["for"], "conversion/trait": body["trait"],
                    "bounds": body["generics"]}
    for kind, data in contexts.items():
        for name in set(paths(data)):
            rows.append((name, form, kind, item["span"]["filename"], parent.get(index, ""),
                         describe(item)))
for row in sorted(rows):
    print(*row, sep="\t")
for name in sorted(targets.values()):
    print(name, dict(sorted(Counter(r[2] for r in rows if r[0] == name).items())), file=sys.stderr)
