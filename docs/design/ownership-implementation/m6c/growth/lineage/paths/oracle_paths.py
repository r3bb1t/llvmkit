"""Forward reachability over legal continuations. No LLVMKit dominator calls."""
from collections import Counter
from itertools import combinations_with_replacement, product
from pathlib import Path
import sys


def check(table):
    nodes = range(3)
    ends = [(), (0,), (1,), (2,), *combinations_with_replacement(nodes, 2)]
    cases = set(product(nodes, range(len(ends)), range(len(ends)), range(8)))
    totals = Counter()
    for row in table.splitlines():
        root, a, b, closed, permitted = map(int, row.split())
        cases.remove((root, a, b, closed))
        edges = [ends[a], ends[b], ()]

        def reaches(start, avoid_source):
            reached = {start}
            if avoid_source:
                reached.discard(0)
            for _ in nodes:
                reached |= {v for u in reached for v in edges[u] if v or not avoid_source}
            return 2 in reached

        # The as-yet unfilled second entry arm can return or branch to
        # any still-open node. A violation is a forward route to T that skips A.
        destinations = [i for i in nodes if not closed & (1 << i)]
        now = reaches(root, False)
        skips = reaches(root, True)
        safe = not skips and not any(reaches(i, True) for i in destinations)
        totals["prefixes"] += 1
        totals["completions"] += 1 + len(destinations)
        totals["admitted"] += permitted
        totals["reachable"] += now
        totals["reachable and admitted"] += bool(now and permitted)
        totals["conservative on unreachable"] += bool(safe and not permitted and not now)
        totals["current dominance would break"] += bool(now and not skips and not safe)
        totals["even with closed target"] += bool(now and not skips and not safe and closed & 4)
        assert not permitted or safe, row
        totals["reachable refusals despite proof"] += bool(now and safe and not permitted)
    assert not cases
    print(dict(totals))
    return totals


if __name__ == "__main__":
    check(Path(sys.argv[1]).read_text())
