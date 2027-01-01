"""Oracle for equal/unequal predecessor cases, three interrupted writes and work counts."""
from collections import Counter
import os
from pathlib import Path
import subprocess as sp
import tempfile
from lab import prepare, build, tools, execute


def program(exe,policy,branch,style,fault=""):
    p = sp.run([exe,policy,branch,style],env=dict(os.environ,PAIR_CUT=fault),
               capture_output=True,timeout=20)
    lines = p.stderr.decode().splitlines()
    assert p.returncode==0,(policy,branch,style,fault,lines[-20:])
    counts = Counter(lines[lines.index("BEGIN")+1:lines.index("END")])
    if fault:
        assert not p.stdout and f"barrier {fault}" in lines
        return
    same = branch=="equal"
    assert counts["start (1, 1, 0, 5)"] and counts["created (3, 3, 0, 5)"]
    assert counts["sealed (3, 1, 0, 5)"] and counts["edge (3, 1, 0, 6)"]
    assert counts["settled (1, 0, 2, 6)" if same else "settled (3, 0, 0, 6)"]
    assert counts["retire"]==2*same and counts["phi"]==2
    assert counts["publish"]==20 and counts["call"]==1
    assert counts["position"]==counts["function"]==(23 if policy=="checked" else 3)
    assert p.stdout.count(b"phi i32")== (1 if same else 3)
    assert b"%folded" not in p.stdout and b", 5\n" in p.stdout
    assert p.stdout.index(b"%z = phi i32") < p.stdout.index(b"%sum = add i32")
    assert b"%sum3 = add i32 " + (b"%0" if same else b"%x2") + b", 2" in p.stdout
    return p.stdout,counts


def check(tmp):
    exe=build(tmp)
    for branch in ("equal","unequal"):
        outputs=set()
        for policy in ("checked","retained","selective","endpoint"):
            a=program(exe,policy,branch,"ordinary")
            b=program(exe,policy,branch,"scoped")
            assert a==b
            ir,c=a
            outputs.add(ir)
            print(branch,policy,{k:v for k,v in c.items() if "(" not in k},flush=True)
        assert len(outputs)==1
        # The source supplies n = argc - 1. The alternative route at 2 bypasses x.
        cases=[]
        for argc in (1,2,3,4,8,19,45):
            n=argc-1
            x=n+int(branch=="unequal" and n not in (0,2))
            fee=n+(20 if n==2 else 10)
            cases.append((argc,(x+2)+x+fee+(n+4)+5+3))
        execute(branch,outputs.pop(),cases)
    for policy in ("checked","retained","selective","endpoint"):
        for fault in ("incoming","call","replace"):
            program(exe,policy,"equal","ordinary",fault)
            print(policy,"blocked",fault)


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        check(tmp)
