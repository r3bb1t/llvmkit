"""Source and behavioral controls. Pass --workspace to also inventory the real production crate."""
from collections import Counter
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
from trial import HERE, RUST, MODES

LINTS = "panic unreachable unwrap_used expect_used indexing_slicing arithmetic_side_effects unimplemented todo panic_in_result_fn".split()
FLAGS = ["-Wclippy::"+lint for lint in LINTS]


def report(data, workspace=False):
    found = Counter()
    for msg in map(json.loads,data.splitlines()):
        if workspace:
            if msg["reason"] != "compiler-message" or msg["target"]["name"] != "llvmkit_ir":
                continue
            msg = msg["message"]
        code = (msg.get("code") or {}).get("code","").removeprefix("clippy::")
        if code in LINTS:
            found[code] += 1
            if os.getenv("VERBOSE"):
                s = next(a for a in msg["spans"] if a["is_primary"])
                print(code, s["file_name"],s["line_start"])
    return dict(sorted(found.items()))


def controls(tmp):
    for name in ("closed","controls"):
        p = sp.run(["clippy-driver","+1.96.0","--edition=2024","--crate-type=lib",
                    "--emit=metadata","--out-dir",tmp,"--error-format=json",
                    *FLAGS,HERE/(name+".rs")],check=True,capture_output=True,text=True)
        counts = report(p.stderr)
        print(name,counts)
        if name == "controls":
            assert set(LINTS[:6]) <= counts.keys()
        else:
            assert not counts
    for mode, flags in MODES.items():
        cmd = [*RUST,*flags,"-Coverflow-checks=yes","--out-dir",tmp]
        sp.run([*cmd,HERE/"controls.rs","--crate-type=lib"],check=True)
        sp.run([*cmd,HERE/"trip.rs","--extern",f"controls={tmp/'libcontrols.rlib'}"],check=True)
        for case, reason in {"admitted":None,"capacity":"capacity overflow",
                             "overflow":"add with overflow","divide":"divide with overflow",
                             "index":"index out of bounds","borrow":"borrowed","drop":"borrowed",
                             "callback":"user callback","conversion":"narrow",
                             "assertion":"assertion failed" if mode=="debug" else None}.items():
            p = sp.run([tmp/"trip",case],capture_output=True,text=True,timeout=10)
            if reason:
                assert p.returncode==101 and reason in p.stderr, (case,p)
            else:
                assert p.returncode==0 and not p.stderr, (case,p)
            print(mode,case,p.returncode)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    with tempfile.TemporaryDirectory() as work:
        controls(Path(work))
    if "--workspace" in sys.argv:
        cmd = ["cargo","+1.96.0","clippy","--locked","-p","llvmkit-ir","--lib","--no-deps",
               "--message-format=json","--",*FLAGS]
        data = sp.check_output(cmd,cwd=HERE.parents[4],text=True,env=dict(os.environ,CARGO_PROFILE_DEV_DEBUG="0"))
        print("llvmkit-ir",report(data,True))
