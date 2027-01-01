"""Compile the actual trial models with alternate, timed drivers."""
import sys
import subprocess as sp
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True
from trial import HERE, TOOLCHAIN, compiler, guard

sp.run(["rustc", TOOLCHAIN, "-Vv"], check=True)
with tempfile.TemporaryDirectory() as d:
    for source in ["sum", "discover"]:
        model, main = (HERE / (source + ".rs")).read_text().split("fn main() {")
        flags = guard() if source == "sum" else []
        if source == "discover":
            # Keep the original driver and its assertions. Hand back the owner
            # instead of rendering or measuring text formatting.
            model = model.replace("fn drive(reverse: bool, width: u16) {",
                                  "fn drive(reverse: bool, width: u16) -> Append {")
            render = 'm.emit(&format!("w{width}_{reverse}"));\n                return;'
            assert model.count(render) == 1
            model = model.replace(render, "return owner;")
        src = Path(d) / "comparison.rs"
        src.write_text(model + (HERE / "measure.rs").read_text())
        exe = Path(d) / source
        sp.run(compiler(src, exe, *flags, "-Copt-level=3", "-Adead_code", "--cfg", source),
               check=True)
        sp.run([exe], check=True)
