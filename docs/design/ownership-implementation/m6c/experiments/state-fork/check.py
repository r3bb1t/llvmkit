"""Compile the fresh branch trial and in-memory counterexamples."""
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

here = Path(__file__).resolve().parent
tc = "+" + sys.argv[1]
original = here.parent / "d13-probe"
sp.run(["rustc", tc, "--version"], check=True)
rows = sp.check_output([
    "cargo", tc, "build", "--locked", "--manifest-path", original / "Cargo.toml",
    "--lib", "-p", "graph", "--message-format=json-render-diagnostics",
], text=True)
guard = next(path for row in map(json.loads, rows.splitlines())
             if row.get("target", {}).get("name") == "generativity"
             for path in row.get("filenames", []) if path.endswith(".rlib"))


def changed(source, old, new):
    if source.count(old) != 1:
        sys.exit(f"missing or ambiguous change: {old}")
    return source.replace(old, new)


src = original / "graph" / "src"
retained = (src / "retained.rs").read_text()
start = retained.index("    pub fn operand<")
operand = retained[start:retained.index("\n}", start)]
graph = changed((src / "lib.rs").read_text(), "mod retained;\npub use retained::*;",
                "impl<'f, P> BlockBuilder<'f, P> {\n" + operand + "\n}")
previous = here.parent / "state-access"


def extend(old, new):
    return (previous / old).read_text() + "\n" + (here / new).read_text()


graph += "\npub mod bridge {\n" + extend("bridge.rs", "bridge.rs") + "\n}"
# Separate exact function/type and builder identity from the duration
# for which a value is known available. Other path markers stay invariant.
graph = changed(graph, "id: ValueId<'f, T>,\n    path: Exact<P>,",
                "id: ValueId<'f, T>,\n    path: PhantomData<fn() -> P>,")
graph += "\nfn visible<P>(_: Exact<P>) -> PhantomData<fn() -> P> { PhantomData }\n"
graph = graph.replace("path: self.path,", "path: visible(self.path),")
package = extend("package.rs", "children.rs")
package = changed(package, "Tag<'s>(PhantomData<fn(&'s ()) -> &'s ()>);",
                  "Tag<'s>(PhantomData<&'s ()>);")
package = changed(package, "Key<'s>(Tag<'s>);", "Key<'s>(PhantomData<fn(&'s ()) -> &'s ()>);")
package = changed(package, "build(Key(Tag(PhantomData)))", "build(Key(PhantomData))")
work = extend("work.rs", "work.rs")
caller = (here / "caller.rs").read_text()
# Reuse the independent trace audit from the last trial.
audit = (here.parent / "queued-pair" / "caller.rs").read_text()
caller = changed(caller, "let trace = owner.finish()?;", "let trace = owner.finish()?; audit(&trace);")
caller += "\n" + audit[audit.index("fn audit("):]


def build(name, source, error=None, *, flat=False):
    kind = "bin" if name == "caller" else "rlib"
    compiler = ["rustc", tc]
    if "--clippy" in sys.argv and not error:
        compiler = ["rustup", "run", tc[1:], "clippy-driver"]
    cmd = compiler + ["--edition=2024", "--crate-name", name, "--crate-type", kind,
                      "-L", f"dependency={out}", "-L", f"dependency={Path(guard).parent}",
                      "--out-dir", out]
    if flat:
        cmd += ["--cfg", 'feature="flat"']
    for lib in {"package": [], "graph": ["package", "generativity"],
                "work": ["graph", "package"], "caller": ["work", "graph", "package"]}[name]:
        path = guard if lib == "generativity" else out / ("lib" + lib + ".rlib")
        cmd += ["--extern", f"{lib}={path}"]
    if error:
        cmd += ["--emit=metadata"]
    else:
        cmd += ["-Dwarnings"]
    proc = sp.run(cmd + ["-"], input=source, text=True, capture_output=True, timeout=60)
    if (error and (not proc.returncode or error not in proc.stderr)) or (not error and proc.returncode):
        sys.exit(f"unexpected {name} result, wanted {error}: {proc.stderr}")
    if error:
        print(name, proc.stderr.splitlines()[0])


with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp)
    for name, source in [("package", package), ("graph", graph), ("work", work), ("caller", caller)]:
        build(name, source)
    sp.run([out / "caller"], check=True)
    build("caller", caller, flat=True)
    sp.run([out / "caller"], check=True)
    if "--clippy" in sys.argv:
        sys.exit(0)

    def reject(old, new, diagnostic):
        build("caller", changed(caller, old, new), diagnostic)

    at = "let changed = {"
    reject(at, """let x = left.builder(&mut owner).state.get(7);
        right.builder(&mut owner).state.set(7, x);
        """ + at, "E0499")
    reject(at, """let mut old = None;
        left.with_builder(&mut owner, |v| old = Some(v.state.get(7)));
        """ + at, "E0521")
    reject(at, """right.builder(&mut owner).state.set(7, saved);
        """ + at, "E0308")
    reject(at, "drop(parent); " + at, "E0382")
    reject(at, "drop(builder); " + at, "E0382")
    reject(at, "drop(left.into_builder(&mut owner).cond_br_new(cond)); " + at, "E0499")
    reject("state.set(key, next);", "state.set(key, block.icmp_gt(next, 0)?);", "E0308")
    swapped = changed(work, "let (left, right)", "let (right, left)")
    build("work", swapped, "lifetime may not live long enough")
    build("work", changed(work, "bridge::yes(l, yes)", "bridge::yes(l, no)"), "E0308")
    # Try a sibling use before the queue has even stored the new blocks.
    cross = changed(work, "block: bridge::yes(l, yes),", "block: first,")
    cross = changed(cross, "block: bridge::no(r, no),", "block: second,")
    split = "let (left, right) = L::split(state, &l, &r);"
    cross = changed(cross, split, split + """
            let mut first = bridge::yes(l, yes);
            let mut second = bridge::no(r, no);
            let input = self.graph.arg();
            let x = first.int_add(self.graph, input, input)?;
            second.int_add(self.graph, x, x)?;
    """)
    build("work", cross, "lifetime may not live long enough")

    # Changing a short-lived child value back to its parent's type, or
    # directly to the sibling's type, would defeat dominance.
    for dest in ["p", "r"]:
        build("caller", caller + """
fn widen<'p: 'l + 'r, 'l, 'r, 'f>(
    x: Value<'f, i64, Tag<'l>>,
) -> Value<'f, i64, Tag<'DEST>> { x }
""".replace("DEST", dest), "lifetime may not live long enough")

    # A perfectly legal Clone implementation can share a mutable slot.
    # Make the getter prefer that slot and route writes to it as well.
    alias = changed(caller, "flag: Option<Flag>,",
                    "flag: Option<Flag>, shared: Rc<Cell<Option<V>>>,")
    alias = changed(alias, "flag: None,", "flag: None, shared: Rc::new(Cell::new(None)),")
    read = "fn get(&self, key: u8) -> V {"
    alias = changed(alias, read, read + """
        if key == 7 && let Some(x) = self.shared.get() { return x; }""")
    write = "fn set(&mut self, key: u8, value: V) {"
    alias = changed(alias, write, write + " if key == 7 { self.shared.set(Some(value)); }")
    # Leave diagnosis of the wrong operand to the independent graph audit.
    alias = changed(alias, "assert_eq!(state.get(7).id(), saved);\n        double",
                    "double")
    alias = changed(alias, "assert_eq!(state.get(7).id(), changed);", "")
    alias = changed(alias, "assert_eq!(v.state.get(7).id(), changed)", "{ let _ = v.state.get(7); }")
    build("caller", alias, "lifetime may not live long enough")

    # The queue knows the selected fields, but only under distinct
    # sites. The storage crate knows the common lifetime, but sees a unit.
    build("work", work + """
fn swap_tests<'f, 'a, 'b, L: Layout<'f>>(
    a: &mut Selected<'f, L, Tag<'a>>, b: &mut Selected<'f, L, Tag<'b>>,
) {
    std::mem::swap(&mut a.test, &mut b.test);
}
""", "lifetime may not live long enough")
    build("package", package + """
fn swap_tests<F: Conditional>(a: &mut Ready<F>, b: &mut Ready<F>) {
    std::mem::swap(&mut a.0.test, &mut b.0.test);
}
""", "E0609")
    build("package", package + """
pub trait Separate: Family { type Test<P>; }
pub struct Split<F: Separate>(pub F::Item<Tag<'static>>, pub F::Test<Tag<'static>>);
pub fn swap_tests<F: Separate>(a: &mut Split<F>, b: &mut Split<F>) {
    std::mem::swap(&mut a.1, &mut b.1);
}
""")
    print("separately stored conditions permitted the internal swap")

    # Counterexample. Replace the three sites by just the parent's
    # when preparing the packages. Keep both visit protections intact.
    def same_site(source):
        return source.replace("'p: 'l + 'r, 'l, 'r", "'p: 'p").replace(
            "for<'p, 'l, 'r>", "for<'p>").replace("Tag<'l>", "Tag<'p>").replace(
            "Tag<'r>", "Tag<'p>").replace("Child<'p, 'l>", "Child<'p, 'p>").replace(
            "Child<'p, 'r>", "Child<'p, 'p>")

    build("package", same_site(package))
    build("graph", graph)
    build("work", same_site(cross))
    print("one common site also allowed a sibling use inside the queue")
    build("work", same_site(work))
    build("caller", same_site(alias))
    bad = sp.run([out / "caller"], text=True, capture_output=True)
    if not bad.returncode or "wrong path" not in bad.stderr:
        sys.exit(f"expected graph audit failure, got {bad}")
    print("shared mutable slot with one common site compiled, audit rejected the trace")
