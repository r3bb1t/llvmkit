"""Compare the public write-once fallback with the actual SSA forwarding map."""
import os
from pathlib import Path
import shutil
import tempfile
from cases import HERE, run, execute

ROOT = HERE.parents[5]


def copy_workspace(tmp):
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(ROOT / name, tmp / name)
    lab = tmp / HERE.relative_to(ROOT)
    for project in (ROOT / "crates", ROOT / "llvmkit", HERE):
        shutil.copytree(project, tmp / project.relative_to(ROOT),
                        ignore=shutil.ignore_patterns("target", "__pycache__", ".git"))
    return lab


def copy_and_probe(tmp):
    lab = copy_workspace(tmp)
    source = tmp / "crates/llvmkit-ir/src/ssa_builder.rs"
    original = source.read_text()
    scan = "if !crate::cfg::predecessors_match(block.to_erased(), recorded) {"
    assert original.count(scan) == 1
    source.write_text(original.replace(scan, 'eprintln!("scan");\n        ' + scan)
                      + "\n" + (HERE / "probe.rs").read_text())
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
    plain, _ = run("visits", "single")
    for mode, expected in [("single", 1), ("reopened", 8), ("scoped", 8)]:
        ir, measured = run("visits", mode, cwd=lab, env=env)
        assert ir == plain
        scans = measured.split("BEGIN\n")[1].split("END\n")[0].splitlines()
        print(mode, "predecessor comparisons", len(scans))
        assert scans == ["scan"] * expected, scans
    execute("visits", plain, [(1, 1), (2, 2)])


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        copy_and_probe(Path(work))
