"""Cross-check the written result matrix against opcodes and expanded rustdoc."""
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
import sys

here = Path(__file__).resolve().parent
base, delta = (here / "results.md").read_text().split("## Pinned main differences")
rows = re.findall(r"^\| ([A-Z]\w*(?:, [A-Z]\w*)*) \| ([^|]+) \|", base, re.M)
ops = Counter(op for group, _ in rows for op in group.split(", "))
assert all(count == 1 for count in ops.values())


def compare(names, definition):
    expected = re.findall(r"^HANDLE_\w+_INST\s*\(\s*\d+,\s*(\w+)\s*,",
                          Path(definition).read_text(), re.M)
    assert expected and Counter(expected) == Counter(names), (set(expected) ^ set(names))
    print(Path(definition).name, len(names), "opcode names accounted for")


compare(ops, sys.argv[1])
if len(sys.argv) > 3:
    changes = re.findall(r"^\| ([A-Z]\w*(?:, [A-Z]\w*)*) \|", delta, re.M)
    revised = (set(ops) - {"Br"}) | {op for group in changes for op in group.split(", ")}
    compare(revised, sys.argv[3])

doc = json.loads(Path(sys.argv[2]).read_text())
local = {i["id"]:i for i in doc["index"].values() if i["crate_id"] == 0}
methods = defaultdict(list)
members = []


def paths(item):
    if isinstance(item, list):
        for part in item:
            yield from paths(part)
    if isinstance(item, dict):
        if "resolved_path" in item:
            yield item["resolved_path"]["path"].split("::")[-1]
        if "qualified_path" in item:
            yield "::" + item["qualified_path"]["name"]
        for part in item.values():
            yield from paths(part)


for i in local.values():
    if "struct" not in i["inner"] or "/ir_builder" not in (i["span"] or {}).get("filename",""):
        continue
    for key in i["inner"]["struct"]["impls"]:
        impl = local[key]["inner"]["impl"]
        if impl["trait"] is not None:
            continue
        for member in impl["items"]:
            f = local[member]
            if "function" not in f["inner"] or f["visibility"] != "public":
                continue
            output = list(paths(f["inner"]["function"]["sig"]["output"]))
            if i["name"] == "IrBuilder":
                methods[f["name"]].append(output)
            members.append((i["name"], f["name"], output))
assert methods
for group, labels in rows:
    examples = re.findall(r"`(\w+)`", labels)
    assert examples or group == "UserOp1, UserOp2", group
    for spelling in examples:
        assert spelling in methods, (group, spelling)
print(len(members), "public inherent methods in builder family, including helpers")
for name in sorted({owner for owner, _, _ in members}):
    all_ = [(m,out) for n,m,out in members if n == name]
    broad = sorted(m for m,out in all_ if {"Value", "ValueId"}.intersection(out))
    dynamic = sorted(m for m,out in all_ if any(k.endswith("Dyn") for k in out))
    projections = sorted(m for m,out in all_ if any(k.startswith("::") for k in out))
    print(name, len(all_), "methods", len(broad), "direct universal paths",
          len(dynamic), "dynamic markers", len(projections), "projections")
    print("direct", ", ".join(broad))
    print("dynamic", ", ".join(dynamic))
    print("projections", ", ".join(projections))
for n,m,out in sorted(members):
    print(n, m, " ".join(out), sep="\t")
