"""Reproduce the placement and cross-block studies. No checkout sources edited."""
from collections import Counter
import os
from pathlib import Path
import subprocess as sp
import tempfile
from prepare import clients, setup
from cases import check_tools, execute, run, LLI, ORDER


def layout(emit):
    first = None
    for mode in ("bare", "eager", "lazy", "boxed"):
        ir, log = emit("layout", mode)
        if first is None:
            first = ir
            print(log.splitlines()[0])
        assert first == ir
        assert log.splitlines().count("attach") == (mode in ("eager", "boxed"))
        assert log.splitlines().count("plain-target") == 1
        assert "pred-match" not in log and "ssa-target" not in log
        print(mode, log.splitlines()[1:])
    execute("ordinary", first, [(1, 2), (2, 3)])


def fork(emit):
    from original import reject_wrong_source
    prices = [(1, 5), (2, 9), (3, 12), (4, 15)]
    for mode in ("small-first", "large-first"):
        ir, log = emit("fork", mode)
        assert ir.count(b"phi i32") == 1
        assert b"%small ]" in ir and b"%large ]" in ir
        assert "forward\nreuse\nhops 1" in log
        assert "refused open" in log and "refused other-root" in log
        execute("fork " + mode, ir, prices)
    ir, log = emit("manual", "valid")
    assert "attach" not in log and "pred-match" not in log
    execute("typed block arguments", ir, prices)
    bad, log = emit("manual", "wrong-source")
    assert "UseBeforeDef" in log
    reject_wrong_source(bad)


def loops(emit):
    reference = None
    for mode, walks, follows in [("local", 1, 1), ("fresh", 8, 8), ("witness", 1, 8)]:
        ir, log = emit("carried", mode)
        if reference is None:
            reference = ir
        assert ir == reference
        assert "refused open" in log and "refused other-root" in log
        counts = Counter(log.split("BEGIN\n")[1].split("END\n")[0].splitlines())
        print(mode, counts)
        assert counts["proof walk"] == walks and counts["visit"] == 4 * walks
        assert counts["edge"] == 5 * walks and counts["hops 0"] == follows
        assert counts["reuse"] == (7 if mode == "witness" else 0)
        assert not counts["legacy-cross"]
        execute(mode, ir, [(n, 3*n+2) for n in range(1, 6)])
    for mode in ("bypass", "through"):
        ir, log = emit("bypass", mode)
        assert "refused open" in log
        assert (b"phi i32" in ir) == (mode == "bypass")
        execute(mode, ir, [(1, 3), (2, 41 if mode == "bypass" else 4),
                           (3, 41 if mode == "bypass" else 6)])


def study(lab, env):
    clients(lab)
    def emit(name, *args):
        return run(name, *args, cwd=lab, env=env)
    layout(emit)
    fork(emit)
    loops(emit)
    saved, trace = emit("saved")
    assert "forward\nhops 1" in trace and "refused other-root" in trace
    execute("ordinary capture", saved, [(1, 3), (2, 2), (3, 3)])
    from oracle_paths import check
    assert check(emit("enumerate")[0].decode())["reachable refusals despite proof"] == 0
    import caller_controls
    caller_controls.check(lab, env)
    if os.environ.get("CHECK_EDITOR") == "1":
        import sys
        sp.run([sys.executable, Path(__file__).with_name("consumer_lsp.py"), lab],
               env=env, check=True)


if __name__ == "__main__":
    check_tools()
    for tool in (LLI, ORDER):
        assert b"LLVM version 22.1.4" in sp.check_output([tool, "--version"])
    with tempfile.TemporaryDirectory() as work:
        study(*setup(Path(work)))
