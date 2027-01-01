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
        model = (HERE / (source + ".rs")).read_text().replace("fn main() {", "fn ordinary_run() {")
        flags = guard() if source == "sum" else []
        if source == "discover":
            # Keep the original driver and its assertions. Hand back the owner
            # instead of rendering or measuring text formatting.
            model = model.replace("fn drive(reverse: bool, width: u16) {",
                                  "fn drive(reverse: bool, width: u16) -> Append {")
            render = 'm.emit(&format!("w{width}_{reverse}"));\n                return;'
            assert model.count(render) == 1
            model = model.replace(render, "return owner;")
            model = model.replace("drive(reverse, width)\n", 'let g=drive(reverse,width); Module(&g.defs).emit("warm");\n')
        src = Path(d) / "comparison.rs"
        driver = (HERE / "measure.rs").read_text().replace(
            "fn main() {", "fn main() { black_box(ordinary_run as fn());")
        src.write_text(model + driver)
        exe = Path(d) / source
        sp.run(compiler(src, exe, *flags, "-Copt-level=3", "--cfg", source),
               check=True)
        sp.run([exe], check=True)
