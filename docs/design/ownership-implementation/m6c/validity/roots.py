"""Continue the existing state-fork trial, rebuilding its sources in a new directory."""
from pathlib import Path
import runpy
import subprocess as sp
import sys
import tempfile

if len(sys.argv) == 1:
    sys.argv.append("1.96.0")
prior = Path(__file__).resolve().parents[1] / "experiments/state-fork/check.py"
model = runpy.run_path(str(prior))
change = model["changed"]
guard = Path(model["guard"])


def compile_trial(name, source, error=None, flat=False):
    kind = "bin" if name == "caller" else "rlib"
    cmd = ["rustc", model["tc"], "--edition=2024", "--crate-name", name,
           "--crate-type", kind, "-Ldependency=" + str(out), "-Ldependency=" + str(guard.parent),
           "-Dwarnings"]
    if flat:
        cmd += ["--cfg", 'feature="flat"']
    for lib in dict(package=[], graph=["package", "generativity"],
                    work=["graph", "package"], caller=["work", "graph", "package"])[name]:
        file = guard if lib == "generativity" else out / ("lib" + lib + ".rlib")
        cmd += ["--extern", f"{lib}={file}"]
    if error:
        cmd += ["--emit=metadata", "-o", out / "rejected.rmeta"]
    else:
        cmd += ["--out-dir", out]
    proc = sp.run(cmd + ["-"], input=source, text=True, capture_output=True)
    if error:
        assert proc.returncode and error in proc.stderr, proc.stderr
        print(name, proc.stderr.splitlines()[0])
    else:
        assert proc.returncode == 0, proc.stderr


with tempfile.TemporaryDirectory() as output:
    out = Path(output)
    graph, work, caller = (model[name] for name in ("graph", "work", "caller"))
    opened = model["package"] + """
pub fn mint<'s>() -> Key<'s> { Key(PhantomData) }
"""
    # Deliberately expose the representation owner's ability to make a tag.
    # Move a pair across, retain its value and move the block back.
    retry = change(model["cross"], "second.int_add(self.graph, x, x)?;", """
        let (shifted, leak) = bridge::store(package::mint(), (first, x));
        let (first, _) = bridge::store(package::mint(), (shifted, leak));
        second.int_add(self.graph, leak, leak)?;
    """)
    compile_trial("package", opened)
    compile_trial("graph", graph)
    compile_trial("work", retry)
    compile_trial("caller", caller)
    bad = sp.run([out / "caller"], text=True, capture_output=True)
    assert bad.returncode and "wrong path" in bad.stderr, bad.stderr
    print("Repeated stamping admitted sibling use, rejected by independent trace")
    graph = change(graph, "pub fn store<'f, 's, P>(_: Key<'s>, (block, value): Pair<'f, P>)",
                   "pub fn store<'f, 's>(_: Key<'s>, (block, value): Pair<'f, Entry>)")

    def only_entry(source):
        return change(source, "pub fn new<P>(block: BlockBuilder<'f, P>, seed: Value<'f, i64, P>",
                      "pub fn new(block: BlockBuilder<'f, graph::Entry>, seed: Value<'f, i64, graph::Entry>")

    compile_trial("graph", graph)
    compile_trial("work", only_entry(retry), "E0308")
    compile_trial("package", model["package"])
    compile_trial("graph", graph)
    compile_trial("work", only_entry(work))
    compile_trial("caller", change(caller, "let saved = {", "drop(entry); let saved = {"), "E0382")
    compile_trial("caller", model["alias"], "lifetime may not live long enough")
    compile_trial("caller", change(caller, "(state.clone(), state)",
                  "(state, state)"), "E0382")
    for flat in (False, True):
        for second in (8, 24):
            measured = change(caller, "double(&mut block, state, 8)?;",
                              f"double(&mut block, state, {second})?;")
            measured = change(measured, "let x = state.get(7);", """
                println!("value bytes {}, state bytes {}", std::mem::size_of_val(&state.get(7)),
                         std::mem::size_of_val(state));
                let x = state.get(7);""")
            if second == 24:
                measured = change(measured, "(1, 1)", "(1, 2)")
                measured = change(measured, "(2, one_write.1 * 2)", "(2, if cfg!(feature=\"flat\") {0} else {3})")
            compile_trial("caller", measured, flat=flat)
            text = sp.check_output([out / "caller"], text=True)
            print("keys 7 and", second, text.strip())
