"""External positive and mutated clients. Require specific Rust diagnostics."""
import json
from pathlib import Path
import subprocess as sp
import tempfile
from lab import HERE,prepare,sync,build


def compiler(tmp):
    lab,env=sync(tmp)
    data=sp.check_output(["cargo","+1.96.0","build","--example","client","--locked",
                          "--message-format=json"],cwd=lab,text=True,env=env)
    libs={m["target"]["name"]:Path(f) for m in map(json.loads,data.splitlines())
          if m["reason"]=="compiler-artifact" for f in m["filenames"] if f.endswith(".rlib")}
    source=tmp/"control.rs"
    cmd=["rustc","+1.96.0","--edition=2024","--error-format=json",
         "-Ldependency="+str(libs["bodies"].parent),source]
    for name in ("bodies","llvmkit_ir","generativity"):
        cmd+=["--extern",f"{name}={libs[name]}"]
    return source,cmd,env,(HERE/"client.rs").read_text()


def run(tmp):
    source,cmd,env,app=compiler(tmp)
    cmd+=["--emit=metadata","-o",tmp/"control.rmeta"]

    def trial(label,text,*codes):
        source.write_text(text)
        p=sp.run(cmd,env=env,text=True,capture_output=True)
        if not codes:
            assert not p.returncode,p.stderr[:1200]
            print(label,"accepted",flush=True)
            return
        rows=[m for m in map(json.loads,p.stderr.splitlines()) if m.get("level")=="error"]
        hits=[m for m in rows if (m.get("code") or {}).get("code") in codes or m["message"] in codes]
        assert p.returncode and hits,(label,p.stderr[:1300])
        print(label,(hits[0].get("code") or {}).get("code"),hits[0]["message"],flush=True)

    def after(needle,stmt):
        assert app.count(needle)==1
        return app.replace(needle,needle+"\n"+stmt)

    origin=("lifetime may not live long enough","E0521")
    trial("actual consumer",app)
    start="let mut compute = p.first();"
    alternating="""
        let mut a = p.first();
        let intermediate = a.int_add(n,1)?;
        let mut b = p.second();
        let input = b.argument();
        let _ = b.int_add(input,1)?;
        let mut a = p.first();
        let _ = a.int_add(intermediate,2)?;
    """
    trial("short receiver loans",after("let n = p.first().argument();",alternating))
    trial("keeping both receivers",after("let n = p.first().argument();",
          "".join(alternating.rsplit("let mut a = p.first();",1))),"E0499")
    trial("nested reborrow",after("let n = p.first().argument();",
          "let _ = p.first().int_add(p.first().argument(), 1)?;"),"E0499")
    trial("overlap",after(start,"let _ = p.second().argument();"),"E0499")
    trial("retarget during loan",after(start,"p.seal_mid()?;"),"E0499")
    trial("access publisher",after(start,"let _ = compute.key;"),"E0616")
    trial("terminate via reborrow",after(start,"compute.ret(x)?;"),"E0624")
    trial("sibling input",after(start,"let _ = compute.int_add(first, saved)?;"),*origin)
    trial("sibling return",app.replace("p.ret_first(due)?","p.ret_first(saved)?"),*origin)
    trial("consume first twice",after("let mut main = p.ret_first(due)?;","let _ = p.first();"),"E0382")
    trial("consume last twice",app.replace("main.ret(final_value)","main.ret(final_value)?; main.ret(saved)"),"E0382")
    trial("wrong width",app.replace("compute.int_add(first, x)?","compute.int_add(first, 9i64)?"),"E0277")
    owner="let (mut owner, vars) = Session::new()?;"
    trial("copy active state",after(owner,"let _ = owner.clone();"),"E0599")
    trial("escape origin",after(owner,"let _ = owner.scoped(policy,|mut p|Ok(p.first().argument()))?;"),*origin)
    trial("one owner twice",after("bind_pair!(pair = owner, policy);",
          "let _ = owner.scoped(policy,|_|Ok(()))?;"),"E0499")
    trial("mixed lexical owners",after(owner,"""
        let (mut second,_) = Session::new()?;
        bind_pair!(one = owner, policy);
        bind_pair!(other = second, policy);
        let mut one = one;
        let mut other = other;
        let alien = other.first().argument();
        let _ = one.first().int_add(alien,1)?;"""),"E0716","E0597",*origin)
    # With one publisher, two permanently captured independent &mut references conflict.
    two="""
        struct Publisher(i32);
        struct Writer<'a>(&'a mut Publisher);
        impl Writer<'_> { fn add(&mut self,n:i32){self.0.0+=n} }
        fn main(){
            let mut p=Publisher(0);
            let mut x=Writer(&mut p);
            x.add(1);
            let mut y=Writer(&mut p);
            y.add(2);
        }
    """
    trial("sequential writers",two)
    trial("two captured publishers",two.replace("y.add(2);","y.add(2); x.add(3);"),"E0499")


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        build(tmp)
        run(tmp)
