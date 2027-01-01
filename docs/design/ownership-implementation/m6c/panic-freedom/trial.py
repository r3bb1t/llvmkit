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
        for before, after in (("y.link(Use::Right(line))","y.link(Use::Left(line))"),
                              ("a.wrapping_add(b)","a.wrapping_sub(b)")):
            text = (HERE/"closed.rs").read_text()
            assert text.count(before)==1
            changed = tmp/"broken.rs"
            changed.write_text(text.replace(before,after))
            sp.run([*RUST,*MODES[mode],"-Coverflow-checks=yes","--out-dir",tmp,changed,
                    "--crate-type=lib"],check=True)
            sp.run([*RUST,*MODES[mode],"-Coverflow-checks=yes",HERE/"exercise.rs",
                    "--extern",f"closed={tmp/'libbroken.rlib'}","-o",tmp/"mutant"],check=True)
            defect = sp.run([tmp/"mutant"],capture_output=True,timeout=20)
            assert defect.returncode==101 and b"assertion" in defect.stderr, defect
            print("detected",after)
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
