"""Check reference coverage with local LLVM release and optional main source."""
from collections import Counter
from pathlib import Path
import re
import sys


def names(path):
    text = Path(path).read_text()
    result = re.findall(r"^HANDLE_\w+_INST\s*\(\s*\d+,\s*(\w+)\s*,", text, re.M)
    assert result and len(set(result)) == len(result), path
    return set(result)


def compare(label, actual, expected):
    missing, extra = sorted(expected - actual), sorted(actual - expected)
    assert not missing and not extra, (label, "missing", missing, "extra", extra)
    print(label, len(actual), "opcode names covered")


assert 2 <= len(sys.argv) <= 3, "python3 catalog.py release/Instruction.def [main/Instruction.def]"
page = Path(__file__).with_name("reference.md").read_text()
base, delta = page.split("## Tracking main\n")
raw = re.compile(r"^\| ([A-Z]\w*(?:, [A-Z]\w*)*) \|", re.M)
groups = raw.findall(base.split("## Arithmetic and predicates\n")[1])
occurrences = Counter(op for group in groups for op in group.split(", "))
assert all(n == 1 for n in occurrences.values()), occurrences
compare("release", set(occurrences), names(sys.argv[1]))
if len(sys.argv) == 3:
    changed = {op for group in raw.findall(delta) for op in group.split(", ")}
    compare("main", (set(occurrences) - {"Br"}) | changed, names(sys.argv[2]))
