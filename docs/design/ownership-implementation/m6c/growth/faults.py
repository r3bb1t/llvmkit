"""Inject interruptions in a disposable copy. The working tree is never edited."""
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
from replay import LAB, execute

ROOT = LAB.parents[4]


def replace(path, anchor, text):
    src = path.read_text()
    assert src.count(anchor) == 1, anchor
    path.write_text(src.replace(anchor, text))


def faults(tmp):
    # A fresh Cargo target keeps the experimental dependency out of the regular cache.
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(ROOT / name, tmp / name)
    lab = tmp / LAB.relative_to(ROOT)
    for project in (ROOT / "crates", ROOT / "llvmkit", LAB, LAB.parent / "emission/refine"):
        shutil.copytree(project, tmp / project.relative_to(ROOT),
                        ignore=shutil.ignore_patterns("target", "__pycache__", ".git"))
    ssa = tmp / "crates/llvmkit-ir/src/ssa_builder.rs"
    for phase, stmt in [
        ("incoming", "edit.append_checked_phi_incoming(payload, phi, value, predecessor);"),
        ("replace", "handle.replace_and_erase_in(&edit, replacement);"),
    ]:
        replace(ssa, stmt, stmt + f'''
        if std::env::var("LAB_INTERRUPT").as_deref() == Ok("{phase}") {{
            std::panic::resume_unwind(Box::new("publication"));
        }}''')
    owner = lab / "examples/billing/engine.rs"
    anchor = "    pub fn snapshot(&self) -> String {"
    replace(owner, anchor, '''
    pub fn check_barrier(&mut self, packet:&mut Batch) {
        assert!(matches!(self.graph.verify_borrowed(), Err(IrError::MutationInterrupted)));
        assert!(matches!(self.graph.resolve(self.fun), Err(IrError::MutationInterrupted)));
        assert!(matches!(self.visit(packet, |_| Ok(())), Err(IrError::MutationInterrupted)));
    }

''' + anchor)
    app = lab / "examples/billing.rs"
    anchor = "    let mut closed = invoice.code.close_inputs(late)?;"
    replace(app, anchor, '''
    if mode == "failpoint" {
        interrupted("publication", || invoice.code.close_inputs(late).map(drop));
        invoice.code.check_barrier(&mut invoice.totals);
        // An independent owner still builds and executes on the same thread.
        let first = peer.first_line(Rules::Library)?;
        let totals = peer.begin(&first, bits, bits)?;
        let mut independent = Invoice { code: peer, totals, done: 0 };
        independent.resume(3)?;
        let mut closed = independent.code.close_inputs(late)?;
        let second = closed.second_line()?;
        closed.ret(&independent.totals, second)?;
        println!("{}", independent.code.verified()?);
        return Ok(());
    }
''' + anchor)
    # A per-process one-shot fires between writes in the first module only.
    replace(ssa, 'if std::env::var("LAB_INTERRUPT").as_deref() == Ok("incoming") {',
            'if trip("incoming") {')
    replace(ssa, 'if std::env::var("LAB_INTERRUPT").as_deref() == Ok("replace") {',
            'if trip("replace") {')
    with ssa.open("a") as out:
        out.write('''
fn trip(where_: &str) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static FIRED: AtomicBool = AtomicBool::new(false);
    std::env::var("LAB_INTERRUPT").as_deref() == Ok(where_) &&
        !FIRED.swap(true, Ordering::Relaxed)
}
''')
    build = dict(os.environ, CARGO_TARGET_DIR=str(tmp / "target"), CARGO_INCREMENTAL="0")
    build.pop("LAB_INTERRUPT", None)
    sp.run(["cargo", "+1.96.0", "build", "--locked", "--example", "billing"],
           cwd=lab, env=build, check=True)
    exe = tmp / "target/debug/examples/billing"
    for phase, rate, result in [("incoming", 43, 94), ("replace", 42, 92)]:
        control = sp.check_output([exe, "library", "37", str(rate)], env=build)
        isolated = sp.check_output([exe, "failpoint", "37", str(rate)],
                                   env=dict(build, LAB_INTERRUPT=phase))
        assert isolated == control
        execute(f"independent after {phase}", isolated, [(1, 89), (2, result)])


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        faults(Path(work))
