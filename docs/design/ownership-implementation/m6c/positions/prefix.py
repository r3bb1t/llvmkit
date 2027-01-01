"""Exercise the current block parameter boundary with no external editing."""
from pathlib import Path
import subprocess as sp
import tempfile
from controls import compiler
from lab import HERE,prepare,tools,execute


def run(tmp):
    source,cmd,env,_=compiler(tmp)
    source.write_text((HERE/"prefix.rs").read_text())
    exe=tmp/"prefix"
    p=sp.run([*cmd,"-o",exe],capture_output=True,env=env,text=True)
    if p.returncode:
        import json
        raise AssertionError("".join(json.loads(m)["rendered"] for m in p.stderr.splitlines()))
    ir=sp.check_output([exe],env=dict(env,PAIR_CUT=""))
    assert ir.count(b"phi i32")==2
    assert ir.rindex(b"phi i32") < ir.index(b"%earlier = add") < ir.index(b"%later = add")
    print(ir.decode())
    execute("prefix",ir,[(n,2*n+1) for n in (1,2,7)])


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        run(tmp)
