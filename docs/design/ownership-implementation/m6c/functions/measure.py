"""Count actual selected sites in a private copy. No changes to the production tree."""
from collections import Counter
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
from replay_frontend import HERE, tools, execute, build

ROOT = HERE.parents[4]


def probe(path, needle, marker):
    text = path.read_text()
    assert text.count(needle) == 1, (path, needle)
    path.write_text(text.replace(needle, f'eprintln!("{marker}");\n        ' + needle))


def setup(tmp):
    lab = tmp / HERE.relative_to(ROOT)
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(ROOT / name, tmp / name)
    for project in (ROOT / "crates", ROOT / "llvmkit", HERE):
        shutil.copytree(project, tmp / project.relative_to(ROOT),
                        ignore=shutil.ignore_patterns("target", "__pycache__", ".git"))
    src = tmp / "crates/llvmkit-ir/src"
    ssa = src / "ssa_builder.rs"
    ir = src / "ir_builder.rs"
    lib = lab / "src/lib.rs"
    for path, needle, marker in [
        (lib, "if bodies.iter().any(|b| b.owner != owner)", "select-set"),
        (lib, "self.publish.key.module().resolve(symbol.0)?;", "target"),
        (lib, "self.publish.key.module().resolve(g.0)?;", "global"),
        (lib, "let arg = self.key.module().resolve(slot.symbol.0)?.params().0.id();", "get-arg"),
        (ssa, "let function = function.admitted_at(module.capability_ref())?;", "admit-function"),
        (ssa, "if block.owner != self.state.id {", "admit-label"),
        (ssa, "if !crate::cfg::predecessors_match(block.to_erased(), recorded) {", "pred-match"),
        (ir, "let label = block.resolve_checked(module_ref)?;", "position"),
        (ir, "let payload = PreparedCall::plain_typed(\n            f.slot_trusting_same_module(),", "typed-call"),
        (src / "module/publication_authority.rs", "owner.require_publishable()?;", "publish"),
    ]:
        probe(path, needle, marker)
    return lab


def main():
    tools()
    real = build("rounds")
    with tempfile.TemporaryDirectory() as work:
        tmp = Path(work)
        lab = setup(tmp)
        env = dict(os.environ, CARGO_TARGET_DIR=str(tmp / "target"), CARGO_INCREMENTAL="0")
        sp.run(["cargo", "+1.96.0", "build", "--locked", "--example", "rounds",
                "--example", "frontend"], cwd=lab, env=env, check=True)
        examples = tmp / "target/debug/examples"
        common = set()
        for mode in ("plain", "direct", "group", "alternate", "wide"):
            p = sp.run([examples / "rounds",mode],check=True,capture_output=True)
            unmodified = sp.check_output([real,mode],stderr=sp.PIPE)
            assert unmodified == p.stdout
            lines = p.stderr.decode().splitlines()
            counts = Counter(lines[lines.index("BEGIN")+1:lines.index("END")])
            print(mode,dict(counts),flush=True)
            assert counts["admit-function"] == dict(plain=0, direct=2, group=4, alternate=69, wide=0)[mode]
            if mode != "wide":
                common.add(unmodified)
            else:
                execute("64 plain bodies", unmodified, [(n,n+192) for n in (1,2,11,38)])
        assert len(common) == 1
        execute("four equal constructions",common.pop(),[(n,n+96) for n in (1,2,11,38)])
        for schedule in ("ABABABABAB","batch"):
            p = sp.run([examples / "frontend",schedule], check=True,capture_output=True)
            counts = Counter(p.stderr.decode().splitlines())
            print(schedule,dict(counts),flush=True)
            assert (counts["target"],counts["global"]) == ((2,1) if schedule=="batch" else (10,10))


if __name__ == "__main__":
    main()
