"""Confirm production capacity overflow without exhausting process memory."""
from integrated import HERE, production
from pathlib import Path
import os
import subprocess as sp
import tempfile

if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    with tempfile.TemporaryDirectory() as work:
        for mode in ("debug","release"):
            cmd = production(mode)
            sp.run([*cmd, HERE/"capacity.rs","--out-dir",work],check=True)
            for case in ("replicate","interleave"):
                p = sp.run([Path(work)/"capacity",case],capture_output=True,text=True,
                           timeout=10,env=dict(os.environ,RUST_BACKTRACE="1"))
                assert p.returncode==101 and "capacity overflow" in p.stderr, p.stderr[:900]
                print(mode,case,p.returncode)
                for line in p.stderr.splitlines():
                    if "capacity overflow" in line or "mask" in line or "capacity_overflow" in line:
                        print(line)

            sp.run([*cmd,HERE/"shape.rs","--out-dir",work],check=True)
            sp.run([Path(work)/"shape"],check=True,timeout=10)
            print(mode, "shape controls passed")
