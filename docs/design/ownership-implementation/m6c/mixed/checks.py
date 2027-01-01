"""Compile external controls and execute a deliberate same-typed ordering error."""
from pathlib import Path
import importlib.util
import json
import subprocess as sp
import tempfile
from lab import HERE,prepare,tools,execute
from exercise import emit

# Reuse Cargo artifact selection with this study's lab.sync and client.
spec=importlib.util.spec_from_file_location("position_controls",HERE.parent/"positions/controls.py")
controls=importlib.util.module_from_spec(spec)
spec.loader.exec_module(controls)


def run(tmp):
    source,cmd,env,app=controls.compiler(tmp)
    assert app==(HERE/"client.rs").read_text()
    def trial(label,src,*want):
        source.write_text(src)
        p=sp.run([*cmd,"--emit=metadata","-o",tmp/"control.rmeta"],env=env,text=True,capture_output=True)
        if not want:
            assert not p.returncode,p.stderr[:1500]
            print(label,"accepted",flush=True)
            return
        errors=[m for m in map(json.loads,p.stderr.splitlines()) if m.get("level")=="error"]
        hits=[m for m in errors if (m.get("code") or {}).get("code") in want or m["message"] in want]
        assert p.returncode and hits,(label,p.stderr[:1500])
        print(label,(hits[0].get("code") or {}).get("code"),hits[0]["message"],flush=True)

    def change(a,b):
        assert app.count(a)==1,a
        return app.replace(a,b)
    trial("client",app)
    args="join.call((n, fee))"
    for label,wrong in [("missing","join.call((n,))"),("extra","join.call((n,fee,n))"),
                        ("wrong family","join.call((n, 9i64))"),("saved directly","join.call((n,m))"),
                        ("ordinal as value","join.call((n,a_key))"),("plain bypass","b.br(join)")]:
        old="b.br_call("+args+")" if label=="plain bypass" else args
        trial(label,change(old,wrong),"E0308")
    trial("wrong receiver",change(args,"via.call((n,fee))"),"E0599")
    trial("use after branch",change("b.br_call("+args+")","b.br_call("+args+")?; b.ret(n)"),"E0382")
    trial("copy active state",change("let join = s.target","let _ = s.clone(); let join = s.target"),"E0599")
    trial("private raw state",change("let join = s.target","let _ = &s.state; let join = s.target"),"E0616")
    trial("second writer",change("let inherited = b.resolve(m)?;",
          "let _other = s.function(); let inherited = b.resolve(m)?;"),"E0499")
    lifetime=("lifetime may not live long enough","E0521")
    trial("mix local origins",app+"""
fn cross<'a,'b>(t:Target,x:Word<'a>,y:Word<'b>) { let _=t.call((x,y)); }
""",*lifetime)
    trial("leaked row",app+"""
fn leak<'a>(s:&mut Session,p:Plain,t:Target)->IrResult<Edge<'a>>{
   s.at(p,|b|Ok(t.call((b.argument(),b.argument()))))
}""",*lifetime)
    trial("capture from scoped",app+"""
fn capture(s:&mut Session,p:Plain)->IrResult<Saved>{
   s.at(p,|mut b|b.retain(b.argument()))
}""")
    # The same two i32 values in the other order are well typed.
    swapped=change(args,"join.call((fee,n))")
    trial("same-width swap",swapped)
    source.write_text(swapped)
    exe=tmp/"wrong"
    sp.run([*cmd,"-o",exe],env=env,check=True)
    ir,_=emit(exe,"unequal","ordinary")
    execute("swapped at alt",ir,[(1,30),(2,98),(3,49),(7,77)])


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        run(tmp)
