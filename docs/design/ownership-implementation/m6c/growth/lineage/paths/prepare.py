"""Build the path study entirely in a private copy. Import the earlier gate."""
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import gate


def change(path, old, new):
    text = path.read_text()
    assert text.count(old) == 1, (path, old)
    path.write_text(text.replace(old, new))


def setup(tmp):
    lab = gate.prepare(tmp)
    src = tmp / "crates/llvmkit-ir/src"
    ssa = src / "ssa_builder.rs"
    # Same compiler and target for an exact copy of the old block payload.
    source = (gate.HERE.parents[5] / "crates/llvmkit-ir/src/basic_block.rs").read_text()
    start = source.index("pub(super) struct BasicBlockData {")
    end = source.index("\n}", start) + 2
    with (src / "basic_block.rs").open("a") as out:
        out.write("\n#[allow(dead_code)]\n" + source[start:end].replace(
            "struct BasicBlockData", "struct BeforeClosure") + "\n")
    with ssa.open("a") as out:
        out.write("\n" + (HERE / "availability.rs").read_text())
        out.write("""
pub fn lab_sizes() -> [usize; 4] {
    [std::mem::size_of::<crate::basic_block::BeforeClosure>(),
     std::mem::size_of::<crate::basic_block::BasicBlockData>(),
     std::mem::size_of::<crate::function::FunctionData>(),
     std::mem::size_of::<crate::value::ValueData>()]
}
""")
    for path, needle, marker in [
        (ssa, "if !crate::cfg::predecessors_match(block.to_erased(), recorded) {", "pred-match"),
        (ssa, "let resolved = self.resolve(*v);", "binding-hit"),
        (ssa, "self.state.resolved.insert(phi, replacement);", "forward"),
        (ssa, "if function.stored_entry_block().is_some() {", "attach"),
        (ssa, "let dest_id = self.admit_block(dest)?;", "ssa-target"),
        (src / "basic_block.rs", "if block_data(m, target).incoming_closed.get() {", "plain-target"),
        (src / "ir_builder/position.rs", "let target = self.positioned_block();", "legacy-cross"),
    ]:
        change(path, needle, f'eprintln!("{marker}");\n        ' + needle)
    # Only the tested attachment has special construction access. No public raw module.
    with (lab / "src/lib.rs").open("a") as out:
        out.write("\nmod attached;\npub use attached::Plain;\npub use history::AtBlock;\n")
    return lab, dict(os.environ, CARGO_TARGET_DIR=str(tmp / "target"), CARGO_INCREMENTAL="0")


def clients(lab):
    for name in ("attached", "history"):
        shutil.copy(HERE / (name + ".rs"), lab / "src" / (name + ".rs"))
    for source in (HERE / "examples").glob("*.rs"):
        shutil.copy(source, lab / "examples" / source.name)


if __name__ == "__main__":
    # Development convenience. Requires a fresh destination.
    tmp = Path(sys.argv[1])
    tmp.mkdir()
    lab, env = setup(tmp)
    print(lab, flush=True)
    sp.run(["cargo", "+1.96.0", "build", "--locked", "-p", "llvmkit-ir"],
           env=env, cwd=lab, check=True)
