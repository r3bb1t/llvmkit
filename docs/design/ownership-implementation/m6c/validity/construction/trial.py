"""Standalone research driver. Use Rust 1.96.0 or stable with locked dependencies."""
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
if __name__ == '__main__':
    name = sys.argv.pop(1)
from check import TOOLCHAIN, compiler, link


def guard():
    manifest = HERE.parents[1] / "experiments/d13-probe/Cargo.toml"
    docs = sp.check_output(["cargo", TOOLCHAIN, "build", "--quiet", "--locked", "--lib",
                            "-p", "graph", "--manifest-path", manifest, "--message-format=json"],
                           text=True)
    path, = [p for row in map(json.loads, docs.splitlines())
             if row.get("target", {}).get("name") == "generativity"
             for p in row.get("filenames", []) if p.endswith(".rlib")]
    return ["--extern", "generativity=" + path]


def check(source, flags, controls, reader=True):
    with tempfile.TemporaryDirectory() as output:
        exe = Path(output) / "run"
        for tag, diagnostic in controls.items():
            cmd = compiler(HERE / source, exe, *flags, "--cfg", tag, "--emit=metadata")
            result = sp.run(cmd, capture_output=True, text=True)
            assert result.returncode and diagnostic in result.stderr, (tag, result.stderr[:1200])
            print(tag, diagnostic)
        sp.run(compiler(HERE / source, exe, *flags), check=True)
        result = sp.run([exe], check=True, text=True, stdout=sp.PIPE, stderr=sp.PIPE if source in ("borrow.rs","publication.rs","chain.rs") else None).stdout
        if reader:
            assert result.startswith("; case ")
            if name == "client":
                ir = dict(chunk.split("\n", 1) for chunk in result.split("; case ")[1:])
                assert ir["plain"] == ir["scoped"]
                assert ir["plain"].splitlines() == [
                    "define i64 @chain(i64 %x, i64 %y, i1 %c) {", "b0:",
                    "  %a0_0 = add i64 %x, %y", "  br label %b1", "b1:",
                    "  %a1_0 = add i64 %a0_0, 42", "  ret i64 %a1_0", "}"]
            if name == "chain":
                texts = dict(chunk.split("\n", 1) for chunk in result.split("; case ")[1:])
                assert len(texts) == 8
                for n in [0,1,3,64]:
                    ir = texts["direct" + str(n)]
                    assert ir == texts["scoped" + str(n)]
                    assert ir.count(" = phi ") == ir.count("br i1 ") == n
                    assert ir.count(" = add ") == ir.count("br label ") == 2 * n
                    assert ir.count("ret i64 ") == 1
            if name == "split":
                assert result.split("; case direct\n")[1].split("; case scoped\n")[0] == result.split("; case scoped\n")[1]
            if name == "sum":
                assert result.count("  %v0 = add i64 %x, %y") == 68
                assert result.count("ret i64 %v0") == 68
                assert result.count(" = add ") == 68
            if name == "discover":
                import re
                texts = dict(chunk.split("\n", 1) for chunk in result.split("; case ")[1:])
                assert len(texts) == 8
                for width in (2, 4, 16, 128):
                    rows = [texts[f"w{width}_{rev}"] for rev in ("true", "false")]
                    for ir in rows:
                        assert "b999" not in ir
                        assert ir.count("call i64 @Odd") == ir.count("call i64 @Even") == 1
                        assert ir.count(" = phi i64") == width + 1
                        assert ir.count("[ %b1_1, %b1 ]") == width + 2
                        assert "%b2_in = phi i64 [ %b1_1, %b1 ], [ %b1_1, %b1 ]" in ir
                        assert "i64 0, label %b1" in ir and "i64 1, label %b2" in ir
                        assert "add i64 %seed, 3" in ir
                        assert set(map(int, re.findall(r"^b(\d+):", ir, re.M))) == set(range(1, width+2))
            sp.run(compiler("read.rs", exe, *link("llvmkit-asmparser")), check=True)
            sp.run([exe], input=result, text=True, check=True)
        else:
            print(result.strip())


if __name__ == '__main__':
    sp.run(["rustc", TOOLCHAIN, "-V"], check=True)
    if name == "sum":
        check("loans.rs", [], dict(reborrow="E0499"), reader=False)
        check("borrow.rs", [], {}, reader=False)
        check("sum.rs", guard(), dict(after="E0382", twice="E0382", width="E0308", foreign="E0716", direct_item="not general enough", stale="E0716",scoped_stale="E0521",
                                     previous="E0308", premature="E0599", escape="lifetime"))
    elif name == "discover":
        check("discover.rs", [], dict(reuse="E0382", block_closed="E0382", ordinary="E0599"))
    elif name == "chain":
        check("chain.rs", guard(), dict(too_early="E0599", again="E0382",
                                       foreign_tail="E0716", wrong_result="E0308",
                                       wrong_callback="E0308", inside="E0308"))
    elif name == "client":
        check("chain.rs", [*guard(), "--cfg", "client"],
              dict(mixed_state="E0716", stale_entry="E0382"))
    elif name == "sealed":
        check("sealed.rs", link("llvmkit-asmparser","llvmkit-ir"),
              dict(raw="E0596", mixed="E0521", owner="E0521", escape="E0521", fabricate="E0308", field="E0609"), reader=False)
    elif name == "split":
        check("split.rs", [], dict(reversed="E0308",swapped="E0521",cross="E0521",unreturned="E0308"))
    elif name == "publication":
        check("publication.rs", [], dict(live="E0505"),reader=False)
        check("../../experiments/publication.rs", [], {},reader=False)
    else:
        raise SystemExit("Unknown trial")
