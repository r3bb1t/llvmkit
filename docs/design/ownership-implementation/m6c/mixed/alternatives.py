"""Compare retaining, simplifying uses and removing physical parameters."""
from pathlib import Path
import tempfile
from exercise import build,emit,prepare,tools,execute


def run(tmp):
    exe=build(tmp)
    for branch in ("equal","unequal"):
        original,events=emit(exe,branch,"ordinary")
        comparison,rechecks=emit(exe,branch,"ordinary","conservative")
        assert original==comparison
        assert events.count("lower-row")==2 and rechecks.count("lower-row")==4
        assert events.count("registered")==rechecks.count("registered")==8
        print(branch,events[0],"lowering calls 4 -> 2, registered 8",flush=True)
    distinct=set()
    for method in ("keep","shortcut","erase"):
        ir,events=emit(exe,"equal","ordinary",method)
        assert (ir,events)==emit(exe,"equal","scoped",method)
        distinct.add(ir)
        removed=method=="erase"
        assert ir.count(b"phi i32")== (2 if removed else 3)
        assert (b"mul i32 %0, 2" in ir)==(method!="keep")
        assert (b"add i32 %0, %0" in ir)==removed
        execute(method,ir,[(1,30),(2,58),(3,44),(4,51),(7,72),(18,149)])
    assert len(distinct)==3
    ir,events=emit(exe,"refuse","scoped")
    assert events.count("registered")==8
    assert ir.count(b"switch i32")==1 and ir.count(b"phi i32")==4
    execute("rejected then retried",ir,[(1,13),(2,13),(3,15),(4,17),(7,23)])


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        run(tmp)
