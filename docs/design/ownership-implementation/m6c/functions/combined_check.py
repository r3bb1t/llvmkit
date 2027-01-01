"""One disposable graph with both active functions, graph seals and retirement."""
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
from replay_frontend import HERE, tools, execute

sys.path.insert(0,str(HERE.parent/"growth/lineage"))
import gate


def fault(path,stmt,phase,guard="true"):
    source = path.read_text()
    assert source.count(stmt)==1
    extra = f"""
        if {guard} && std::env::var("PAIR_CUT").as_deref()==Ok("{phase}") {{
            std::panic::resume_unwind(Box::new("cut"));
        }}"""
    path.write_text(source.replace(stmt,stmt+extra))


def prepare(tmp):
    gate.prepare(tmp)
    src = tmp/"crates/llvmkit-ir/src"
    fault(src/"ssa_builder.rs","edit.append_checked_phi_incoming(payload, phi, value, predecessor);","incoming")
    fault(src/"ssa_builder.rs","handle.replace_and_erase_in(&edit, replacement);","replace")
    ir = src/"ir_builder.rs"
    stmt = "let id = push_instruction(edit, ty, Some(bb_id), kind, name);"
    assert ir.read_text().count(stmt)==1
    ir.write_text(ir.read_text().replace(stmt,'let lab_call = name.as_deref()==Some("recur");\n        '+stmt))
    fault(ir,stmt,"call","lab_call")


def run(tmp):
    lab = tmp/HERE.relative_to(HERE.parents[4])
    shutil.copytree(HERE,lab,dirs_exist_ok=True,ignore=shutil.ignore_patterns("target","__pycache__"))
    shutil.copy(HERE/"capture.rs",lab/"src/capture.rs")
    with (lab/"src/lib.rs").open("a") as out:
        out.write("\nmod capture;\npub use capture::Saved;\n")
    shutil.copy(HERE/"combined.rs",lab/"examples/combined.rs")
    env=dict(os.environ,CARGO_TARGET_DIR=str(tmp/"target"),CARGO_INCREMENTAL="0")
    sp.run(["cargo","+1.96.0","build","--locked","--example","combined"],cwd=lab,env=env,check=True)
    for mode in ("equal","unequal","call","incoming","replace"):
        p=sp.run([tmp/"target/debug/examples/combined",mode],env=dict(env,PAIR_CUT=mode),
                 capture_output=True,timeout=20)
        print(mode,p.stderr.decode().strip(),flush=True)
        assert not p.returncode
        if mode in ("equal","unequal"):
            assert p.stdout.count(b"phi i32")==int(mode=="unequal")
            assert p.stderr.splitlines()==([b"hops 1",b"hops 0"] if mode=="equal" else [b"hops 0"]*2)
            execute(mode,p.stdout,[(n,2*n+3+2*int(n>1 and mode=="unequal")) for n in (1,2,7,30)])
        else:
            assert not p.stdout and f"barrier {mode}".encode() in p.stderr


if __name__=="__main__":
    tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        run(tmp)
