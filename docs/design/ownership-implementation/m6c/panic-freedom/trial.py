"""Compile the isolated model and an external caller in both checked profiles."""
from pathlib import Path
import subprocess as sp
import tempfile
from integrated import HERE, RUST, lab

MODES = {"debug": ["-Copt-level=0", "-Cdebug-assertions=yes"],
         "release": ["-Copt-level=3", "-Cdebug-assertions=no"]}

BAD = [
    ("E0382", "b.ret(bx); b.int_add(bx,bx);"),
    ("E0521", "Body::default().visit(|mut c| {c.int_add(bx,c.argument());}).unwrap();"),
    ("E0499", "b.scoped(|e| { b.int_add(bx,e.argument()); });"),
    ("E0308", "b.int_add(bx,bx.source());"),
]


def run(tmp, mode):
    cmd = [*RUST, *MODES[mode], "-Coverflow-checks=yes", "--out-dir", tmp]
    sp.run([*cmd, HERE/"closed.rs", "--crate-type=lib"], check=True)
    cmd.extend(["--extern", f"closed={tmp/'libclosed.rlib'}"])
    for code, line in BAD:
        src = tmp/"bad.rs"
        src.write_text("use closed::Body;fn main(){Body::default().visit(|mut b|{let bx=b.argument();"
                       +line+"}).unwrap();}")
        p = sp.run([*cmd, src, "--emit=metadata"], text=True, capture_output=True)
        assert p.returncode and code in p.stderr, (line, p.stderr)
    print(mode, "rejected", [c for c,_ in BAD])
    sp.run([*cmd, HERE/"exercise.rs"], check=True)
    if mode == "release":
        sp.run([*cmd, HERE.parent/"publication/kernel.rs", "--crate-type=lib"], check=True)
        sp.run([*cmd, HERE/"sample.rs", "--extern", f"kernel={tmp/'libkernel.rlib'}"], check=True)
        sp.run([tmp/"sample"], check=True)
    ir = sp.check_output([tmp/"exercise"],timeout=20)
    lab.execute("closed "+mode, ir, [(n,2*(n+42)) for n in (1,2,9,17)])


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    lab.tools()
    with tempfile.TemporaryDirectory() as work:
        for profile in MODES:
            run(Path(work),profile)
