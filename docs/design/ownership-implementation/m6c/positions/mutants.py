"""Falsification controls for observers and the identity of a read."""
from pathlib import Path
import subprocess as sp
import tempfile
from controls import compiler
from lab import prepare, tools, execute
from exercise import program


def run(tmp):
    source,cmd,env,app=compiler(tmp)
    exe=tmp/"faulty"
    anchor="let n = p.first().argument();"
    use="compute.int_add(first, x)?"
    assert app.count(anchor)==app.count(use)==1

    def emit(text):
        source.write_text(text)
        sp.run([*cmd,"-o",exe],env=env,check=True)
        return {b:program(exe,"retained",b,"ordinary") for b in ("equal","unequal")}

    baseline=emit(app)
    observed=emit(app.replace("let first = p.first().int_add(x, 2)?;", """
    for _ in 0..32 {
        assert_eq!(pure(&mut p, |p| p.first().peek(v.x))?, Pending);
        assert!(matches!(pure(&mut p, |p| p.first().peek(v.peer)),
                         Err(IrError::SsaForeignVariable)));
    }
    let first = p.first().int_add(x, 2)?;"""))
    assert app.count("let first = p.first().int_add(x, 2)?;")==1 and observed==baseline
    print("extra pending and refused peeks left counts, steps and IR unchanged",flush=True)

    def irs(text):
        return {b:ir for b,(ir,_) in emit(text).items()}

    correct={b:ir for b,(ir,_) in baseline.items()}
    hidden=irs(app.replace(anchor,anchor+"""
        let before = p.snapshot()?;
        assert_eq!(p.first().peek(v.spare)?, Missing);
        p.first().assign(v.spare, n)?;
        assert_ne!(before, p.snapshot()?);
        assert_eq!(p.first().peek(v.spare)?, Exact);
    """))
    assert hidden==correct
    print("extra binding detected in private state, identical emitted bytes",flush=True)

    # Type, scope, position and dominance are all correct. The algorithm is wrong.
    rebound=irs(app.replace(use,"compute.int_add(first, new)?"))
    sibling=irs(app.replace(use,"compute.int_add(first, z)?"))
    for branch in correct:
        assert len({table[branch] for table in (correct,rebound,sibling)})==3
        cases=[[],[],[]]
        for n in (0,1,2,3,7):
            x=n+int(branch=="unequal" and n not in (0,2))
            z=n+(20 if n==2 else 10)
            other=(x+2)+z+(n+4)+5+3
            for row,operand in zip(cases,(x,n+4,z)):
                row.append((n+1,other+operand))
            assert len({row[-1] for row in cases})==3
        for label,table,row in zip(("original","latest binding","unrelated phi"),
                                   (correct,rebound,sibling),cases):
            execute(branch+" "+label,table[branch],row)


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        run(tmp)
