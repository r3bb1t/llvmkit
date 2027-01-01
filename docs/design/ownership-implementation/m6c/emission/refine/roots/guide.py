"""Compile the exact Rust excerpts in recommendation.md as an external caller."""
from pathlib import Path
import json
import re
import subprocess as sp
import sys
import tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from oracle import check_tools, verify


def source():
    text = Path("recommendation.md").read_text()
    lexical, scoped, helpers, state, step = re.findall(r"```rust\n(.*?)\n```", text, re.S)
    caller = Path("examples/movable.rs").read_text()
    update = caller[caller.index("fn update<"):caller.index("impl Session")]
    return f"""#![forbid(unsafe_code)]
use roots::*;
{helpers}
{state}
{update}
impl Session {{
    fn step(&mut self, n: usize) -> Result<(), Admission> {{
        {step}
        self.visits += 1;
        Ok(())
    }}
}}
fn ordinary() -> Result<String, Error> {{
    {lexical}
    owner.ir()
}}
fn outer() -> Result<String, Error> {{
    {scoped}
    owner.ir()
}}
fn main() -> Result<(),Error> {{
    println!("; case ordinary\\n{{}}",ordinary()?);
    println!("; case outer\\n{{}}",outer()?);
    let mut s = Session {{
        function: OwnedFunction::new("test")?, visits: 0, current: None
    }};
    s.step(3).unwrap();
    s.step(2).unwrap();
    assert_eq!(s.visits,2);
    let mut owner = s.function.with_entry(|b| {{
        let x = b.admit(s.current.as_ref().unwrap()).unwrap();
        b.ret(x)
    }});
    println!("; case session\\n{{}}",owner.ir()?);
    Ok(())
}}
"""


def run(tc):
    check_tools()
    output = sp.check_output(["cargo", tc, "build", "--locked", "--lib",
                              "--message-format=json"], text=True)
    rows = [r for r in map(json.loads,output.splitlines()) if r["reason"]=="compiler-artifact"]
    libs = {r["target"]["name"]: Path(p) for r in rows for p in r["filenames"] if p.endswith(".rlib")}
    dirs = {Path(f).parent for r in rows for f in r["filenames"]}
    search = ["-Ldependency="+str(folder) for folder in sorted(dirs)]
    with tempfile.TemporaryDirectory() as tmp:
        rust = Path(tmp)/"guide.rs"
        rust.write_text(source())
        exe = Path(tmp)/"guide"
        sp.run(["rustc", tc, "--edition=2024", "-Dwarnings", str(rust),
                *search,
                "--extern","roots="+str(libs["roots"]),"-o",str(exe)],check=True)
        out = sp.check_output([exe],text=True)
        for item in out.split("; case ")[1:]:
            label, ir = item.split("\n",1)
            verify(label,ir)


if __name__=="__main__":
    run("+"+sys.argv[1])
