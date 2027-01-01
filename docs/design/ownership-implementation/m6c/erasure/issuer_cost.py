"""Read optimized Rust IR from the issued-operation model."""
import json
from pathlib import Path
import re
import shutil
import subprocess as sp
import sys
import tempfile

messages = sp.check_output(["cargo", "+1.96.0", "build", "--locked", "--example", "issuance",
                            "--message-format=json"], text=True)
guard, = (file for row in map(json.loads, messages.splitlines())
          if row["reason"] == "compiler-artifact" and row["target"]["name"] == "generativity"
          for file in row["filenames"] if file.endswith(".rlib"))
with tempfile.TemporaryDirectory() as work:
    out = Path(work)
    for name in ("arena", "op"):
        shutil.copyfile(f"examples/issuance/{name}.rs", out/f"{name}.rs")
    shutil.copyfile("issuer_cost.rs", out/"issuer_cost.rs")
    cmd = ["rustc", "+1.96.0", "--edition=2024", "-O", "--extern", "generativity="+guard,
           "-Adead_code", "-Dwarnings", "--out-dir", work, str(out/"issuer_cost.rs")]
    sp.run(cmd, check=True)
    sp.run([out/"issuer_cost"], check=True)
    sp.run(cmd + ["--emit=llvm-ir"], check=True)
    ir = (out/"issuer_cost.ll").read_text()
    if "--ir" in sys.argv:
        print(ir)
    for name in ("project", "admit", "step"):
        section = re.search(r"^; issuer_cost::" + name + r"\n.*?^}", ir, flags=re.M | re.S)
        assert section, name
        print(section[0])
