"""Check future availability against actual completions and the LLVMKit verifier."""
from collections import Counter
from itertools import product
from pathlib import Path
import subprocess as sp
import sys
import tempfile
sys.dont_write_bytecode = True
from check import compiler, link, TOOLCHAIN

# Each switch on i1 has two distinct possible case keys in addition to default.
# A dash means not yet present. The default destinations are always present.
destinations = ("first", "join", "later", "exit")
tables = list(product(("-", *destinations), repeat=4))


def switch(name, default, pair):
    arms = " ".join(f"i1 {k}, label %{v}" for k, v in enumerate(pair) if v != "-")
    return f"{name}:\n  switch i1 %c, label %{default} [ {arms} ]"


def emit(t, use_phi):
    before, after = t[:2], t[2:]
    inputs = ["[ %v, %normal ]"]
    inputs += ["[ 0, %before ]"] * before.count("join")
    inputs += ["[ 1, %later ]"] * after.count("join")
    use = "%x = phi i32 " + ", ".join(inputs) if use_phi else "%x = add i32 %v, 0"
    return f"""declare i32 @callee()
declare i32 @personality(...)
define i32 @f(i1 %c) personality ptr @personality {{
entry:
  br label %before
{switch("before", "first", before)}
first:
  %v = invoke i32 @callee() to label %normal unwind label %unwind
normal:
  br label %join
unwind:
  %exception = landingpad {{ ptr, i32 }} cleanup
  resume {{ ptr, i32 }} %exception
join:
  {use}
  br label %later
{switch("later", "exit", after)}
exit:
  ret i32 0
}}
"""


def bypass(t, future):
    # The normal edge that defines %v is removed. An incomplete switch can
    # grow outgoing edges only if at least one selector value is still free.
    def arms(pair):
        if future and "-" in pair:
            return set(destinations)
        return set(pair) - {"-"}
    edges = dict(entry={"before"}, before={"first"} | arms(t[:2]),
                 first={"unwind"}, later={"exit"} | arms(t[2:]))
    seen = set()
    todo = ["entry"]
    while todo:
        n = todo.pop()
        if n not in seen:
            seen.add(n)
            todo.extend(edges.get(n, set()))
    return "join" in seen


with tempfile.TemporaryDirectory() as output:
    exe = Path(output) / "reader"
    sp.run(["rustc", TOOLCHAIN, "-V"], check=True)
    sp.run(compiler("inspect.rs", exe, *link("llvmkit-asmparser")), check=True)
    inputs = "".join(f"; case {k}_{kind}\n" + emit(t, kind) for k, t in enumerate(tables)
                     for kind in (0, 1))
    read = sp.run([exe], input=inputs, text=True, capture_output=True, check=True)
    results = dict(s.split(" ", 1) for s in read.stdout.splitlines())
    assert len(results) == 2 * len(tables)
    accepted = {}
    for i, t in enumerate(tables):
        assert results[f"{i}_1"] == "accepted", (t, results[f"{i}_1"])
        row = results[f"{i}_0"]
        assert row == "accepted" or (row.startswith("verify ") and "UseBeforeDef" in row), row
        accepted[t] = row == "accepted"
        assert accepted[t] != bypass(t, False)
    totals = Counter()
    histories = 0
    for t in tables:
        # Use the actual verdict on each allowed later table as the oracle.
        later = list(product(*[("-", *destinations) if v == "-" else (v,) for v in t]))
        histories += len(later)
        stable = all(accepted[complete] for complete in later)
        assert stable != bypass(t, True), t
        totals["stable" if stable else "at_risk" if accepted[t] else "invalid"] += 1
    print(len(results), "modules,", histories, "prefix/completion pairs,", dict(totals))
