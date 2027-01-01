"""External consumers of the unchanged dependency with explicit overflow settings."""
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
from origins import HERE, RUST

sys.path.insert(0, str(HERE.parent/"mixed"))
import lab


def production(profile):
    env = dict(os.environ, CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS="true",
               CARGO_PROFILE_DEV_OVERFLOW_CHECKS="true")
    command = ["cargo", "+1.96.0", "build", "--locked", "--lib", "--message-format=json"]
    if profile == "workspace":
        env["CARGO_PROFILE_RELEASE_OPT_LEVEL"] = "1"
    if profile in ("release","workspace"):
        command.append("--release")
    data = sp.check_output(command, cwd=HERE.parent/"functions", env=env, text=True)
    artifact = next(m for m in map(json.loads, data.splitlines())
                    if m["reason"] == "compiler-artifact" and m["target"]["name"] == "llvmkit_ir")
    library = next(Path(f) for f in artifact["filenames"] if f.endswith(".rlib"))
    print(profile, artifact["profile"], flush=True)
    assert artifact["profile"]["overflow_checks"]
    assert artifact["profile"]["opt_level"] == {"debug":"0","release":"3","workspace":"1"}[profile]
    assert artifact["profile"]["debug_assertions"] == (profile == "debug")
    return [*RUST, "-C", "overflow-checks=yes", "-C", "opt-level="+artifact["profile"]["opt_level"],
            "-C", "debug-assertions=" + ("yes" if profile == "debug" else "no"),
            "--extern", f"llvmkit_ir={library}", "-Ldependency=" + str(library.parent)]


def run(tmp, profile):
    cmd = production(profile)
    source = (HERE / "consumer.rs").read_text()
    for receiver in ("foreign", "foreign.as_view()"):
        changed = tmp / "missing.rs"
        changed.write_text(source.replace("let key = n.id();", f"let key = n.id(); let _={receiver}.view(key);"))
        p = sp.run([*cmd, changed, "--emit=metadata", "--out-dir", tmp],
                   capture_output=True, text=True)
        assert p.returncode and "E0599" in p.stderr and "`view`" in p.stderr, p.stderr[:800]
    print(profile, "both panicking views absent")
    sp.run([*cmd, "--crate-name", "precision", "--crate-type=lib", HERE.parent/"erasure/src/lib.rs",
            "--out-dir", tmp], check=True)
    cmd.extend(["--extern", f"precision={tmp/'libprecision.rlib'}"])
    for caller in [HERE / "consumer.rs", HERE.parent / "publication/reenter.rs",
                   HERE.parent / "erasure/examples/billing.rs"]:
        sp.run([*cmd, caller, "--out-dir", tmp], cwd=HERE.parent/"functions",
               env=dict(os.environ, CARGO_MANIFEST_DIR=str(HERE.parent/"functions")), check=True)
        exe = tmp / caller.stem
        if caller.stem == "billing":
            for mode, bits in (("library", 37), ("custom", 137), ("interrupt", 37)):
                ir = sp.check_output([exe, mode, str(bits), "43"], timeout=25)
                assert b"phi i32" in ir and b"alloca %Record" in ir
                lab.execute(profile + " " + mode, ir, [(1,89),(2,94),(3,97),(4,100)])
        else:
            ir = sp.check_output([exe], timeout=25)
            lab.execute(profile + " " + caller.stem, ir,
                        [(n, 2*(n+42)+13 if caller.stem=="consumer" else n+45) for n in (1,2,9,17)])
        exe.unlink()


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    lab.tools()
    with tempfile.TemporaryDirectory() as work:
        for mode in sys.argv[1:] or ("debug","release","workspace"):
            assert mode in ("debug","release","workspace")
            run(Path(work), mode)
