"""Condense the TSV by file and member spelling for human review."""
import collections
import sys
from pathlib import Path

def load(filename):
    return collections.Counter(tuple(s.split("\t")) for s in Path(filename).read_text().splitlines())

normal, extended = map(load, sys.argv[1:3])
extra = extended - normal
for filename in sys.argv[3:]:
    extended.update(load(filename))
by_file = collections.defaultdict(lambda: collections.defaultdict(set))
for row in extended:
    name, form, use, file, owner, member = row
    if name == "Type":
        continue
    group = {"input":"in", "output":"out", "conversion/trait":"trait"}.get(use, use)
    if group == "other":
        group = form
    by_file[file][name + " " + group].add(member + ("*" if extra[row] else ""))

print("""# Expanded value inventory by source file

Production d16a033b. [Derivation, limitations and LSP evidence](inventory.md).
Run the rustdoc and surface.py commands there. Each row groups resolved
mentions by file, target and signature position. Member names are
deduplicated across impls. A star marks an additional hidden-mode
occurrence within llvmkit-ir. See the TSV for parent impls and repeats.
Other crates are inspected in hidden mode only. The secondary Type
inventory stays in the TSV. An input may be a narrowing conversion.
An output may be nested several layers deep.
""")
for path in sorted(by_file):
    print(f"## [{path}](../../../../../{path})\n")
    for key, names in sorted(by_file[path].items()):
        print("*", key, "—", ", ".join(f"\x60{m}\x60" for m in sorted(names)))
    if path != max(by_file):
        print()
