"""Recompile the earlier isolated graph with a small bridge. No workspace edits."""
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

here = Path(__file__).resolve().parent
original = here.parent / "d13-probe"
tc = "+" + sys.argv[1]
sp.run(["rustc", tc, "--version"], check=True)
rows = sp.check_output([
    "cargo", tc, "build", "--locked", "--manifest-path", original / "Cargo.toml",
    "--lib", "-p", "graph", "--message-format=json-render-diagnostics",
], text=True)
guard = next(path for row in map(json.loads, rows.splitlines())
             if row.get("target", {}).get("name") == "generativity"
             for path in row.get("filenames", []) if path.endswith(".rlib"))
src = original / "graph" / "src"
# Keep the path-checked operand projection, omit the previous queue entirely.
retained = (src / "retained.rs").read_text()
start = retained.index("    pub fn operand<")
operand = retained[start:retained.index("\n}", start)]
graph = (src / "lib.rs").read_text().replace(
    "mod retained;\npub use retained::*;",
    "impl<'f, P> BlockBuilder<'f, P> {\n" + operand + "\n}")
graph += "\npub mod bridge {\n" + (here / "bridge.rs").read_text() + "\n}"
package, queue, caller = [(here / (name + ".rs")).read_text()
                          for name in ("package", "queue", "caller")]


def build(name, source, error=None):
    kind = "bin" if name == "caller" else "rlib"
    compiler = ["rustc", tc]
    if "--clippy" in sys.argv and not error:
        compiler = ["rustup", "run", tc[1:], "clippy-driver"]
    cmd = compiler + ["--edition=2024", "--crate-name", name, "--crate-type", kind,
           "-L", f"dependency={out}", "-L", f"dependency={Path(guard).parent}",
           "--out-dir", out, "--error-format=short"]
    for lib in {"package": [], "graph": ["package", "generativity"],
                "queue": ["graph", "package"], "caller": ["queue", "graph"]}[name]:
        path = guard if lib == "generativity" else out / ("lib" + lib + ".rlib")
        cmd += ["--extern", f"{lib}={path}"]
    if error:
        cmd += ["--emit=metadata", "-Awarnings"]
    else:
        cmd += ["-Dwarnings"]
    proc = sp.run(cmd + ["-"], input=source, text=True, capture_output=True, timeout=60)
    if (error and (not proc.returncode or error not in proc.stderr)) or (not error and proc.returncode):
        sys.exit(f"unexpected {name} result, wanted {error}: {proc.stderr}")
    if error:
        print(name, proc.stderr.splitlines()[0])


def changed(source, old, new):
    if source.count(old) != 1:
        sys.exit(f"missing or ambiguous change: {old}")
    return source.replace(old, new)


def expect_bad_trace():
    result = sp.run([out / "caller", "0"], text=True, capture_output=True)
    if not result.returncode or "wrong path" not in result.stderr:
        sys.exit(f"expected graph audit failure, got {result}")


with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp)
    for name, source in [("package", package), ("graph", graph), ("queue", queue), ("caller", caller)]:
        build(name, source)
    for depth in ["0", "128"]:
        sp.run([out / "caller", depth], check=True)
    if "--clippy" in sys.argv:
        sys.exit(0)
    build("caller", changed(caller, "Pending::new(right, y)", "Pending::new(right, x)"), "E0308")
    build("caller", changed(caller, "slot.set(next);", "slot.set(next.id());"), "E0308")
    build("caller", changed(caller, "item.ret(&mut f)?;", "item.ret(&mut f)?; item.ret(&mut f)?;"), "E0382")
    swapped = changed(caller, "let mut work = VecDeque::from([b, a]);",
                      "std::mem::swap(&mut a, &mut b); let mut work = VecDeque::from([a, b]);")
    build("caller", swapped)
    sp.run([out / "caller", "4"], check=True)
    cross = """
pub fn exchange<'f>(a: &mut Pending<'f>, b: &mut Pending<'f>) {
    a.0.lend(|left| b.0.lend(|right| std::mem::swap(&mut left.value, &mut right.value)));
}
"""
    build("queue", queue + cross, "E0521")
    build("queue", queue + cross.replace("Pending<'f>", "Pending<'static>"), "E0521")
    build("queue", queue + changed(cross, "std::mem::swap(&mut left.value, &mut right.value)",
                                  "assert_ne!(left.value.id(), right.value.id())"))
    build("queue", queue + cross.replace(".value", ".block"), "E0521")
    build("queue", queue + cross.replace("a.0.lend", "a.0.0.lend"), "E0616")
    build("queue", queue + """
pub fn crossed<'f>(a: Pending<'f>, b: Pending<'f>, f: &mut Function<'f>) -> Result<()> {
    a.0.consume(|left| b.0.consume(|right| left.block.ret(f, right.value)))
}
""", "E0521")
    build("queue", queue + """
pub fn overlap<'f>(a: &mut Pending<'f>, b: &mut Pending<'f>, f: &mut Function<'f>) {
    let (_, mut x) = a.builder(f);
    let (_, y) = b.builder(f);
    x.set(y.get());
}
""", "E0499")
    build("package", package + """
pub fn exchange<F: Family>(a: &mut Package<F>, b: &mut Package<F>) {
    std::mem::swap(&mut a.0.value, &mut b.0.value);
}
""", "E0609")
    swap = """
pub fn exchange<'f, 'l, 'r>(
    a: &mut Value<'f, i64, bridge::Stored<'l>>,
    b: &mut Value<'f, i64, bridge::Stored<'r>>,
) {
    std::mem::swap(a, b);
}
"""
    build("graph", graph + swap, "lifetime may not live long enough")
    build("graph", graph + changed(swap, "std::mem::swap(a, b);",
                                   "std::mem::swap(&mut a.id, &mut b.id);"))
    # A deliberate fault inside the representation. A bare ID still has
    # the right width and function. It has lost the site, so this compiles.
    raw = changed(graph, "pub fn set(&mut self, value: Value<'f, i64, Active<'w>>) {",
                  "pub fn replace_id(&mut self, id: ValueId<'f, i64>) { *self.value = id; }\n"
                  "    pub fn set(&mut self, value: Value<'f, i64, Active<'w>>) {")
    build("graph", raw)
    build("queue", queue)
    bad_slot = changed(caller, "assert_eq!(field.get().id(), input.id());",
                       "field.replace_id(saved);")
    build("caller", bad_slot)
    expect_bad_trace()
    print("injected raw ID write compiles, wrong path found by the independent trace audit")

    # Deliberately expose the storage lifetime to the queue. Change no other
    # part of the call contract. The formerly rejected exchange must now run.
    weak = changed(package, "for<'s> FnOnce(&'a mut F::Item<'s>)", "FnOnce(&'a mut F::Item<'static>)")
    build("package", weak)
    build("graph", graph)
    build("queue", queue + cross)
    marker = "let mut work = VecDeque::from([b, a]);"
    broken = changed(caller, marker, "queue::exchange(&mut a, &mut b); " + marker)
    broken = changed(broken, "assert_eq!(field.get().id(), saved);", "")
    build("caller", broken)
    expect_bad_trace()
    print("weakened loan compiles, wrong path found by the independent trace audit")
