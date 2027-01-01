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


def study(lab, env):
    clients(lab)
    def emit(name, *args):
        return run(name, *args, cwd=lab, env=env)
    layout(emit)
    fork(emit)


if __name__ == "__main__":
    check_tools()
    for tool in (LLI, ORDER):
        assert b"LLVM version 22.1.4" in sp.check_output([tool, "--version"])
    with tempfile.TemporaryDirectory() as work:
        study(*setup(Path(work)))
