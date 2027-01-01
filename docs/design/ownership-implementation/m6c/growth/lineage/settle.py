"""Read exact typed IDs after the last automatic simplification, then drop history."""
from pathlib import Path
import os
import subprocess as sp
import tempfile
from cases import HERE, check_tools, execute, run
from forward import copy_workspace


def experiment(tmp):
    lab = copy_workspace(tmp)
    # This special query examines identity only. It never issues a local word.
    probe = (HERE / "probe.rs").read_text()
    position = "        self.positioned()?;\n"
    assert probe.count(position) == 1
    with (tmp / "crates/llvmkit-ir/src/ssa_builder.rs").open("a") as out:
        out.write("\n" + probe.replace(position, ""))
    (lab / "src/history.rs").write_text((HERE / "direct.rs").read_text() + "\n"
                                        + (HERE / "settled.rs").read_text())
    with (lab / "src/lib.rs").open("a") as out:
        out.write("\npub use history::{Settled, ExactGraph};\n")
    receipt = (lab / "examples/receipt.rs").read_text()
    before = "let mut peer = Graph::new()?;"
    assert receipt.count(before) == 1
    # Keep the actual prefix after a refused publication. Use a separate graph
    # because the backend finish may close pending destinations even on refusal.
    receipt = receipt.replace(before, """
    let mut pending = Graph::new()?;
    let task = begin(&mut pending)?;
    let id = pending.argument()?;
    let (pending, _) = pending.checked_graph().err().unwrap();
    assert_eq!(id, pending.argument()?);
    assert!(pending.prefix().contains("bill"));
    let _ = task;
    """ + before)
    old = 'println!("{}", owner.verified()?);'
    assert receipt.count(old) == 1
    excerpt = """
    let mut done = owner.checked_graph().map_err(|(_, e)| e)?;
    assert!(matches!(done.exact(peer_job.old), Err(IrError::SsaForeignFunction)));
    let price = done.exact(job.old)?;
    let billed = done.exact(job.charged)?;
    assert_ne!(price, billed);
    assert_eq!(done.exact(stale.old)?, price);
    let mut queue = vec![(done.release_history(), price, billed)];
    let (graph, price, billed) = queue.pop().unwrap();
    assert_eq!(graph.observe(price)?, price);
    assert_eq!(graph.observe(billed)?, billed);
    assert_eq!(graph.observe(arg)?, arg);
    println!("{}", graph.ir());
    """
    app = lab / "examples/receipt.rs"
    app.write_text(receipt.replace(old, excerpt))
    env = dict(os.environ, CARGO_TARGET_DIR=str(tmp / "target"), CARGO_INCREMENTAL="0")
    for mode, second in [("equal", 87), ("distinct", 89)]:
        ir, _ = run("receipt", mode, cwd=lab, env=env)
        assert ir == run("receipt", mode)[0]
        execute("exact after dropping history " + mode, ir, [(1, 86), (2, second)])
    for mutation, error in [
        ("let _ = owner.argument();", "borrow of moved value"),
        ("let _ = done.exact(job.old);", "borrow of moved value"),
        ("let _ = graph.exact(job.old);", "no method named"),
        ("let _ = graph.observe(job.old);", "mismatched types"),
    ]:
        app.write_text(receipt.replace(old, excerpt + mutation))
        p = sp.run(["cargo", "+1.96.0", "build", "--locked", "--example", "receipt"],
                   cwd=lab, env=env, text=True, capture_output=True)
        assert p.returncode and error in p.stderr, p.stderr[-1300:]
        print(mutation, error)


if __name__ == "__main__":
    check_tools()
    with tempfile.TemporaryDirectory() as work:
        experiment(Path(work))
