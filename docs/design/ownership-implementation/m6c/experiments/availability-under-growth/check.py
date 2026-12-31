"""Compile the linked caller and the independent type experiment."""

import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

here = Path(__file__).resolve().parent
toolchain = "+" + sys.argv[1]


def compiler(package, manifest):
    log = sp.check_output([
        "cargo", toolchain, "build", "--locked", "--lib", "--manifest-path", manifest,
        "-p", package, "--message-format=json-render-diagnostics",
    ], text=True)
    libs = {row["target"]["name"]: Path(f) for row in map(json.loads, log.splitlines())
            if row["reason"] == "compiler-artifact" for f in row["filenames"]
            if f.endswith((".rlib", ".dll", ".so", ".dylib"))}
    name = package.replace("-", "_")
    args = ["rustc", toolchain, "--edition=2024", "-Dwarnings", "--extern", f"{name}={libs[name]}"]
    for folder in sorted({p.parent for p in libs.values()}):
        args += ["-L", f"dependency={folder}"]
    return args


def reject(source, old, new, diagnostic):
    if source.count(old) != 1:
        raise ValueError(f"moved control: {old}")
    result = sp.run(rustc + ["--emit=metadata", "--out-dir", tmp, "-"],
                    input=source.replace(old, new), capture_output=True, text=True)
    if result.returncode == 0 or diagnostic not in result.stderr:
        raise SystemExit(f"unexpected result for {new}\n{result.stderr}")
    print(f"rejected {new} ({diagnostic})", file=sys.stderr)


with tempfile.TemporaryDirectory() as tmp:
    binary = Path(tmp) / "caller"
    sp.run(["rustc", toolchain, "--version"], check=True, stdout=sys.stderr)
    rustc = compiler("llvmkit-ir", here.parents[5] / "Cargo.toml")
    if "--mixed" in sys.argv:
        mixed = here / "mixed.rs"
        cmd = rustc
        if "--clippy" in sys.argv:
            cmd = ["rustup", "run", sys.argv[1], "clippy-driver", *rustc[2:]]
        sp.run(cmd + [mixed, "-o", binary], check=True)
        sp.run([binary], check=True)
        reject(mixed.read_text(), "let mut moved = state;",
               "let mut moved = state; state.get();", "E0382")
        sys.exit(0)
    sp.run(rustc + [here / "linked.rs", "-o", binary], check=True)
    sp.run([binary], check=True)
    rustc = compiler("graph", here.parent / "d13-probe" / "Cargo.toml")
    sp.run(rustc + [here / "incoming.rs", "-o", binary], check=True)
    sp.run([binary], check=True)
    source = (here / "incoming.rs").read_text()
    reject(source, "attach(second, &shared)", "attach(second, &from_left)",
           "this definition is not available on the selected path")
    reject(source, "join.incoming((x,))", "join.incoming((cond,))", "E0308")
    reject(source, "join.incoming((x,))", "join.incoming((x.id(),))", "E0308")
    reject(source, "join.seal();", "join.seal(); let _ = shared.value;", "E0505")
