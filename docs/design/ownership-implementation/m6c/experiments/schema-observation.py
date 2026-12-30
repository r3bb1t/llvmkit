"""Report existing schema fixture outcomes without changing the library.

Run from the worktree root. Requires Python 3 and the locked Cargo dependencies.
The historical caller is deliberately executed as a separate process.
"""
import json
from pathlib import Path
import subprocess as sp
import sys
import tarfile
import tempfile

root = Path(__file__).resolve().parent
version = sys.argv[1]
if version not in ("1.96.0", "1.101.0", "stable"):
    raise SystemExit("use 1.96.0, 1.101.0 or stable")
toolchain = "+" + version
sp.run(["rustc", toolchain, "--version"], check=True)
build = sp.check_output([
    "cargo", toolchain, "build", "--locked", "--lib", "-p", "llvmkit-ir",
    "--message-format=json", "--quiet"
], text=True)
artifacts = [r for r in map(json.loads, build.splitlines())
             if r["reason"] == "compiler-artifact"]
library, = [p for r in artifacts if r["target"]["name"] == "llvmkit_ir"
            for p in r["filenames"] if p.endswith(".rlib")]
rustc = ["rustc", toolchain, "--edition=2024", "--extern", f"llvmkit_ir={library}"]
for path in sorted({Path(f).parent for r in artifacts for f in r["filenames"]}):
    rustc += ["-L", f"dependency={path}"]

nominal = (root / "nominal.rs").read_text()
with tarfile.open(root.parent / "recovery.tar.gz") as archive:
    prior = archive.extractfile("prior-variance/probe.rs").read().decode()
plain = prior.replace("#![allow(coherence_leak_check)]", "")
assert plain != prior


def observe(name, src, *options, execute=False):
    with tempfile.TemporaryDirectory() as work:
        binary = Path(work) / name
        command = rustc + ["--crate-name", name, "-o", binary, *options]
        if not execute:
            command += ["--emit=metadata", "--crate-type=lib"]
        result = sp.run(command + ["-"], input=src, text=True, capture_output=True)
        print(name, "compiler status", result.returncode)
        if result.stderr:
            print("\n".join(result.stderr.strip().splitlines()[:5]))
        if execute and result.returncode == 0:
            run = sp.run([binary], text=True, capture_output=True)
            print(name, "execution status", run.returncode)
            print(run.stderr.strip())


observe("nominal", nominal, "-Dwarnings")
observe("invariant", nominal, "-Dwarnings", "--cfg", "invariant_control")
observe("two_default", plain)
observe("two_strict", plain, "-Dwarnings")
observe("archived", prior + "\n" + (root / "variance-runtime-main.rs").read_text(),
        "-Dwarnings", execute=True)
