"""Alternative one-entry memo only in the exclusive SSA attachment."""
from collections import Counter
from pathlib import Path
import tempfile
from prepare import clients, setup, change, HERE
from cases import check_tools, run, execute
from oracle_paths import check
from study import fork


def build(tmp):
    lab, env = setup(tmp)
    ssa = tmp / "crates/llvmkit-ir/src/ssa_builder.rs"
    change(ssa, "    block_order: Vec<ValueSlot>,",
           "    block_order: Vec<ValueSlot>,\n    last_place: Option<LabPlace>,")
    change(ssa, "            block_order: Vec::new(),",
           "            block_order: Vec::new(),\n            last_place: None,")
    for item in ("LabPlace", "LabTerm"):
        change(ssa, "#[derive(Clone, Copy)]\npub struct " + item,
               "#[derive(Clone, Copy, Debug)]\npub struct " + item)
    with ssa.open("a") as out:
        out.write("\n" + (HERE / "memo.rs").read_text())
    clients(lab)
    history = lab / "src/history.rs"
    change(history, "let (id, _) = b.lab_prove(d.saved)?;",
           "let (id, _) = b.lab_cached(d.saved)?;")
    # Use ordinary resolution only, including the first observation.
    app = lab / "examples/carried.rs"
    change(app, 'let proof = ir.scope(|g| {', 'ir.scope(|g| {')
    change(app, 'let (initial, proof) = b.admit(p.start)?;',
           'let initial = b.resolve_ssa(p.start)?.value;')
    change(app, "Ok(proof)", "Ok(())")
    change(app, """let initial = if repeat == "witness" {
                    b.reuse(proof)?
                } else {
                    b.resolve_ssa(p.start)?.value
                };""", "let initial = b.resolve_ssa(p.start)?.value;")
    change(app, "let initial = b.reuse(proof)?;", "let initial = b.resolve_ssa(p.start)?.value;")
    assert ".reuse(" not in app.read_text() and ".admit(" not in app.read_text()
    return lab, env


def compare(lab, env):
    def emit(name, *args):
        return run(name, *args, cwd=lab, env=env)
    print(emit("layout", "bare")[1].strip())
    fork(emit)
    saved, trace = emit("saved")
    assert "forward\nreuse\nhops 1" in trace
    assert "refused other-root" in trace and "proof universal" in trace
    execute("ordinary capture with memo", saved, [(1, 3), (2, 2), (3, 3)])
    local, _ = emit("carried", "local")
    ir, log = emit("carried", "fresh")
    assert local == ir
    counts = Counter(log.split("BEGIN\n")[1].split("END\n")[0].splitlines())
    print("automatic", counts)
    assert counts["visit"] == 4 and counts["edge"] == 5
    assert counts["proof walk"] == 1 and counts["reuse"] == 7
    execute("memo", ir, [(i, 3*i+2) for i in range(1,6)])
    for mode in ("through", "bypass"):
        ir, log = emit("bypass", mode)
        assert "refused open" in log
        execute(mode, ir, [(1, 3), (2, 4 if mode == "through" else 41)])
    assert check(emit("enumerate")[0].decode())["reachable refusals despite proof"] == 0


if __name__ == "__main__":
    check_tools()
    with tempfile.TemporaryDirectory() as work:
        compare(*build(Path(work)))
