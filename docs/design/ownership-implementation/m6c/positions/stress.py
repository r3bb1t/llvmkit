"""Count repeated uses of one retired definition and an unrelated surviving PHI."""
from collections import Counter
import os
from pathlib import Path
import subprocess as sp
import tempfile
from lab import prepare,build,execute,tools


def run(tmp):
    exe=build(tmp)
    for branch in ("equal","unequal"):
        for pattern in ("repeat","stripe"):
            seen=set()
            for policy in ("checked","retained","selective","endpoint"):
                p=sp.run([exe,policy,branch,"ordinary",pattern],
                         env=dict(os.environ,PAIR_CUT=""),check=True,capture_output=True,timeout=20)
                seen.add(p.stdout)
                lines=p.stderr.decode().splitlines()
                counts=Counter(lines[lines.index("BEGIN")+1:lines.index("END")])
                print(branch,pattern,policy,next(x for x in lines if x.startswith("sizes")),
                      {k:v for k,v in counts.items() if "(" not in k},flush=True)
                assert counts["position"]==(31 if policy=="checked" else 3)
                assert counts["publish"]==28
                if policy in ("selective","endpoint"):
                    if branch=="equal":
                        assert counts["memo"]==(8 if pattern=="repeat" else 4)
                        assert counts["hops 1"]==1
                    else:
                        assert counts["link-probe"]==0 and counts["no-retirements"]==11
            assert len(seen)==1
            cases=[]
            for argc in (1,2,3,4,8):
                n=argc-1
                x=n+int(branch=="unequal" and n not in (0,2))
                z=n+(20 if n==2 else 10)
                extra=8*x if pattern=="repeat" else 4*(x+z)
                cases.append((argc,x+2+x+extra+z+n+4+5+3))
            execute(branch+" "+pattern,seen.pop(),cases)


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        run(tmp)
