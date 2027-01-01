"""Compare the public write-once fallback with the actual SSA forwarding map."""
import os
from pathlib import Path
import shutil
import tempfile
from cases import HERE, run, execute

ROOT = HERE.parents[5]


def copy_and_probe(tmp):
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(ROOT / name, tmp / name)
    lab = tmp / HERE.relative_to(ROOT)
    for project in (ROOT / "crates", ROOT / "llvmkit", HERE):
        shutil.copytree(project, tmp / project.relative_to(ROOT),
                        ignore=shutil.ignore_patterns("target", "__pycache__", ".git"))
    with (tmp / "crates/llvmkit-ir/src/ssa_builder.rs").open("a") as out:
        out.write("\n" + (HERE / "probe.rs").read_text())
    shutil.copy(HERE / "direct.rs", lab / "src/history.rs")
    env = dict(os.environ,CARGO_TARGET_DIR=str(tmp / "target"),CARGO_INCREMENTAL="0")
    for mode,cases in [("equal",[(1,86),(2,87)]),("distinct",[(1,86),(2,89)])]:
        ref, counts = run("receipt",mode)
        ir, measured = run("receipt",mode,cwd=lab,env=env)
        assert ir == ref
        assert "variables 3" in counts and "variables 1" in measured, measured
        hops = [int(x.split()[1]) for x in measured.splitlines() if x.startswith("hops ")]
        print(mode,"saved read",hops[::2],"emitted add",hops[1::2])
        assert hops[::2] == [0,1,2 if mode=="equal" else 1,1]
        assert hops[1::2] == [0,0,0,0]
        execute("direct "+mode, ir, cases)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        copy_and_probe(Path(work))
