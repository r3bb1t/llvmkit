"""An SSA capture can retire to a second provisional result that later retires."""
from collections import Counter
import os
from pathlib import Path
import subprocess as sp
import tempfile
from controls import compiler
from lab import prepare,tools,execute


def run(tmp):
    source,cmd,env,app=compiler(tmp)
    exe=tmp/"chain"
    def change(old,new):
        nonlocal app
        assert app.count(old)==1,old
        app=app.replace(old,new)
    change("Session::new()?",'Session::fixture(Some(args[3]=="dependent"))?')
    change("let folded =", """let s = p.first().use_var(v.spare)?;
    assert_eq!(p.first().inspect(s)?, Pending);
    let folded =""")
    change("p.seal_join()?;", """p.seal_join()?;
    assert_eq!(p.first().inspect(s)?, Redirected);
    let first_s = p.first().int_add(first, s)?;
    let observed = p.snapshot()?;
    assert_eq!(p.first().inspect(s)?, Redirected);
    assert_eq!(observed, p.snapshot()?);""")
    change("p.seal_mid()?;", """p.seal_mid()?;
    let first = p.first().int_add(first_s, s)?;
    assert_eq!(p.first().inspect(s)?, Redirected);""")
    change('fault == "replace"', 'fault == "winner"')
    change("cut(|| p.seal_mid());", """cut(|| p.seal_mid());
        assert!(matches!(p.first().inspect(s), Err(IrError::MutationInterrupted)));
        assert!(matches!(p.first().int_add(first_s, s), Err(IrError::MutationInterrupted)));""")
    # Keep the optional repeated-use stress loop off for this distinct experiment.
    change("if !pattern.is_empty()", 'if pattern=="repeat"')
    source.write_text(app)
    sp.run([*cmd,"-o",exe],env=env,check=True)
    for style in ("ordinary","scoped"):
        p=sp.run([exe,"endpoint","equal",style,"dependent"],env=dict(os.environ,PAIR_CUT="winner"),
                 timeout=20,capture_output=True)
        assert not p.returncode and not p.stdout and b"barrier winner" in p.stderr,p.stderr[-800:]
        assert b"hops 1" in p.stderr and b"\nmemo\n" not in p.stderr
        print("replacement cut blocked cached use",style)
    for branch in ("equal","unequal"):
        for target in ("independent","dependent"):
            outputs=set()
            for policy in ("checked","retained","selective","endpoint"):
                modes=[]
                for style in ("ordinary","scoped"):
                    p=sp.run([exe,policy,branch,style,target],env=dict(os.environ,PAIR_CUT=""),
                             timeout=20,capture_output=True)
                    assert not p.returncode,(policy,branch,target,p.stderr[-800:])
                    lines=p.stderr.decode().splitlines()
                    counts=Counter(lines[lines.index("BEGIN")+1:lines.index("END")])
                    modes.append((p.stdout,counts))
                assert modes[0]==modes[1]
                ir,c=modes[0]
                outputs.add(ir)
                print(branch,target,policy,{k:v for k,v in c.items() if "(" not in k},flush=True)
                assert c["position"]==(26 if policy=="checked" else 3)
                assert c["retire"]==(4 if branch=="equal" else 2)
                assert c["publish"]==25
                assert c["sealed (4, 2, 1, 5)"]
                assert c["settled (1, 0, 4, 6)" if branch=="equal" else "settled (3, 0, 2, 6)"]
                if policy=="endpoint":
                    changed=branch=="equal" and target=="dependent"
                    assert c["survives"]==int(not changed)
                    assert c["retired-again"]==c["hops 2"]==int(changed)
                    assert c["endpoint-probe"]==int(target=="dependent")
            assert len(outputs)==1
            cases=[]
            for n in (0,1,2,3,7):
                m=n+int(branch=="unequal" and n!=0)
                x=n if n==2 else m
                s=m if target=="dependent" else n
                z=n+(20 if n==2 else 10)
                cases.append((n+1,(x+2)+s+s+x+z+n+4+5+3))
            execute(branch+" "+target,outputs.pop(),cases)


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        run(tmp)
