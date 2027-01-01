"""Production-backed explicit SSA retention, plus LLVM execution."""
import os
from pathlib import Path
import subprocess as sp
import sys
HERE = Path(__file__).resolve().parent
sys.path.insert(0,str(HERE.parent))
from replay import check_tools, execute, LLI, ORDER


def run(example,*args, cwd=HERE, env=None):
    cmd = ["cargo","+1.96.0","run","--locked","--quiet","--example",example,"--",*args]
    p=sp.run(cmd, cwd=cwd, env=env or os.environ, capture_output=True, timeout=240)
    if p.returncode:
        raise RuntimeError(p.stderr.decode()[-2200:])
    return p.stdout, p.stderr.decode()


def receipts():
    for name,expected in [("equal", [(1,86),(2,87)]), ("distinct",[(1,86),(2,89)])]:
        ir,log=run("receipt",name)
        assert ir.count(b"phi i32") == int(name == "distinct")
        assert b"%next = add i32" in ir
        print(name, log.strip())
        execute(name, ir, expected)


def cycles():
    for mode,second in [("equal",42),("distinct",43)]:
        ir,_=run("cascade",mode)
        assert ir.count(b"phi i32") == (0 if mode=="equal" else 2)
        execute("cascade "+mode,ir,[(1,42),(2,second),(3,42)])
    scores=[(1,3),(2,22),(3,48),(4,88),(5,135)]
    for mode in ["early","late"]:
        ir,_=run("nested",mode)
        for link in (b"[ %following, %latch ]", b"[ %current, %latch ]", b"[ %next, %inner ]"):
            assert link in ir
        assert b"%unit = phi" not in ir and b"add i32 %current, 1" in ir
        execute("nested "+mode,ir,scores)
    ir,_=run("nested","same")
    assert b"%current = phi i32" in ir and b"%following = phi i32" in ir
    execute("constant swap",ir,[(n,3*n*n) for n in range(1,6)])
    ir,_=run("keep")
    assert ir.count(b"[ 42, %entry ]") == 2 and b"phi i32" in ir
    execute("preserved explicit PHI",ir,[(1,42),(2,42)])
    ir,log=run("refusal")
    assert not ir and "completion refused" in log
    print(log.strip())
    ir,_=run("unseeded")
    assert b"poison" not in ir
    execute("strict cycle (entry only)",ir,[(1,1),(2,2)])


if __name__ == "__main__":
    check_tools()
    for tool in (LLI,ORDER):
        assert b"LLVM version 22.1.4" in sp.check_output([tool,"--version"])
    receipts()
    cycles()
