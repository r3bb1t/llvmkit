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


if __name__ == "__main__":
    check_tools()
    for tool in (LLI,ORDER):
        assert b"LLVM version 22.1.4" in sp.check_output([tool,"--version"])
    receipts()
