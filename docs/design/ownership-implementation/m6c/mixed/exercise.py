"""Compare hidden state, emitted IR and executions against separate oracles."""
import os
from pathlib import Path
import subprocess as sp
import tempfile
from lab import build,prepare,tools,execute


def emit(exe,case,style,*extra):
    p=sp.run([exe,case,style,*extra],env=dict(os.environ,PAIR_CUT=""),
             timeout=20,capture_output=True)
    assert p.returncode==0,(case,style,p.stderr.decode()[-1700:])
    return p.stdout,p.stderr.decode().splitlines()


def run(tmp):
    exe=build(tmp)
    for case in ("equal","unequal"):
        ir,events=emit(exe,case,"ordinary")
        assert (ir,events)==emit(exe,case,"scoped")
        assert events.count("project")==2 and events.count("registered")==8
        assert ir.count(b"phi i32")== (3 if case=="equal" else 5)
        body=ir.split(b"join:")[1]
        rows=[l for l in body.splitlines() if b" = phi i32 " in l]
        assert len(rows)==(3 if case=="equal" else 4)
        for row in rows:
            assert row.count(b"%via ]")==3 and row.count(b"%alt ]")==1,row
        assert body.rindex(b"phi i32")<body.index(b"add i32")
        print(case,events.count("project"),"projections",events.count("registered"),"explicit inputs",
              [e for e in events if e.startswith("State")][-1],flush=True)
        cases=[]
        for n in (1,2,3,4,7,18):
            x=n+int(case=="unequal" and n not in (1,2))
            fee=n+(20 if n==2 else 10)
            z=fee+(3 if n==2 else 2)
            cases.append((n,5*x+fee+1+z))
        execute(case,ir,cases)
    for schedule in ("early","later"):
        ir,events=emit(exe,schedule,"ordinary")
        assert (ir,events)==emit(exe,schedule,"scoped")
        assert events.count("project")==2 and events.count("registered")==8
        rows=[l for l in ir.splitlines() if b" = phi i32 " in l]
        assert len(rows)==3
        for row in rows:
            assert row.count(b"%body ]")==3 and row.count(b"%entry ]")==1
        assert rows[1].count(b"[ %2, %body ]")==3
        assert b"%running = phi" in rows[2] and b"%tag = phi" not in ir
        cases=[]
        for n in (1,2,3,7,10,15):
            acc=n+1
            for i in range(n,0,-1):
                acc+=i
            cases.append((n,acc+n+5+1+n))
        execute("mixed loop "+schedule,ir,cases)
    for schedule in ("scatter","reverse"):
        ir,events=emit(exe,schedule,"ordinary")
        assert (ir,events)==emit(exe,schedule,"scoped")
        assert events.count("project")==3 and events.count("registered")==10
        assert events.count("lower-row")==3
        rows=[l for l in ir.splitlines() if b" = phi i32 " in l]
        assert len(rows)==5
        for i,row in enumerate(rows):
            assert row.count(b"%dispatch ]")==2
            assert row.count(b"%late ]")==int(i<3)
            if i<3:
                assert (row.index(b"%dispatch ]")>row.index(b"%late ]"))==(schedule=="reverse")
        cases=[(n,4*n+(12 if n in (1,3) else 30 if n==4 else 11)) for n in range(1,8)]
        execute(schedule,ir,cases)


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        run(tmp)
