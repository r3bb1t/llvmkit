"""Interleave two five-visit definitions, then execute each distinct program."""
from itertools import combinations
import json
from pathlib import Path
import subprocess as sp
import sys
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "growth"))
from replay import check_tools, execute, LLI, ORDER


def build(name):
    lines = sp.check_output(["cargo", "+1.96.0", "build", "--locked", "--example", name,
                             "--message-format=json"], text=True, cwd=HERE)
    return next(row["executable"] for row in map(json.loads, lines.splitlines())
                if row["reason"] == "compiler-artifact" and row.get("executable"))


def tools():
    check_tools()
    for tool in (LLI, ORDER):
        assert "LLVM version 22.1.4" in sp.check_output([tool, "--version"], text=True)


def cases():
    # 7 units of tariff for each pair, the odd residue costs 2 + 1,
    # base 7 and 6 for the three source wrappers.
    return [(n, 13 + 7 * (n // 2) + 3 * (n % 2)) for n in (1, 2, 3, 4, 9, 18, 40)]


def main():
    tools()
    observed = sp.check_output([build("independence")])
    execute("read-only observation",observed,[(n,n) for n in (1,2,9,38)])
    exe = build("frontend")
    unique = {}
    for where in combinations(range(10), 5):
        schedule = "".join("A" if i in where else "B" for i in range(10))
        ir = sp.check_output([exe, schedule])
        assert ir.count(b"phi i32") == 2 and b"@late_external" in ir
        unique.setdefault(ir, []).append(schedule)
    assert sum(map(len, unique.values())) == 252
    print("distinct scheduled IR", len(unique), flush=True)
    for ir, schedules in unique.items():
        execute(f"{schedules[0]} x{len(schedules)}", ir, cases())
    batch = sp.check_output([exe, "batch"])
    assert b"@late_external" not in batch
    execute("one scoped batch", batch, cases())
    wrong = sp.check_output([exe, "batch", "wrong"])
    assert b"call i32 @odd" not in wrong
    changed = [(n, 13 + 2*n) for n, _ in cases()]
    assert all(x != y for (_, x), (_, y) in zip(changed, cases()))
    execute("wrong same-signature callee", wrong, changed)


if __name__ == "__main__":
    main()
