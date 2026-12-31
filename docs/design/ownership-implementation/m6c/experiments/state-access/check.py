"""Compile the field access trial and in-memory counterexamples."""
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
graph += "\npub mod bridge {\n" + (here / "bridge.rs").read_text() + "\n}"
package, work, caller = [(here / (name + ".rs")).read_text()
                         for name in ("package", "work", "caller")]
# Reuse the independent trace audit from the last trial.
audit = (here.parent / "queued-pair" / "caller.rs").read_text()
caller = changed(caller, "let trace = owner.finish()?;", "let trace = owner.finish()?; audit(&trace);")
caller += "\n" + audit[audit.index("fn audit("):]


def build(name, source, error=None):
    kind = "bin" if name == "caller" else "rlib"
    compiler = ["rustc", tc]
    if "--clippy" in sys.argv and not error:
        compiler = ["rustup", "run", tc[1:], "clippy-driver"]
    cmd = compiler + ["--edition=2024", "--crate-name", name, "--crate-type", kind,
                      "-L", f"dependency={out}", "-L", f"dependency={Path(guard).parent}",
                      "--out-dir", out]
    for lib in {"package": [], "graph": ["package", "generativity"],
                "work": ["graph", "package"], "caller": ["work", "graph"]}[name]:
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


with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp)
    for name, source in [("package", package), ("graph", graph), ("work", work), ("caller", caller)]:
        build(name, source)
    run = sp.run([out / "caller"], capture_output=True, text=True)
    if run.returncode or "after update" not in run.stderr:
        sys.exit(f"unexpected unwind control: {run}")
    print(run.stdout.strip(), "and user unwind recovered")
    if "--clippy" in sys.argv:
        sys.exit(0)

    def reject(old, new, diagnostic):
        build("caller", changed(caller, old, new), diagnostic)

    reject("new(right, y, app)", "new(right, x, app)", "E0308")
    reject("block.int_add(state.total, derived)?", "block.int_add(state.total, state.read_adjusted(block, step)?)?", "E0499")
    reject("Some(block.icmp_gt(state.total, 0)?)", "Some(state.total)", "E0308")
    reject('state.set("last", state.total);', 'state.set("last", state.total.id());', "E0308")
    reject("state.steps += 1;", "state.total.id = step.id();", "E0616")
    reject("a.ret(&mut owner)?;", "a.ret(&mut owner)?; a.ret(&mut owner)?;", "E0382")
    at = "let saved = {"
    reject(at, """make_guard!(another);
        let (mut foreign, _) = Owner::new(another)?;
        let _ = a.builder(&mut foreign);
        """ + at, "E0716")
    reject("add_named(&mut block, state, \"last\")?.unwrap()",
           "add_named(&mut Concrete, state, \"last\")?.unwrap()", "E0277")
    reject(at, """let old = a.builder(&mut owner).state.total;
        b.builder(&mut owner).state.total = old;
        """ + at, "E0499")
    reject(at, """let old = a.builder(&mut owner).state.get("step").unwrap();
        b.builder(&mut owner).state.set("step", old);
        """ + at, "E0499")
    reject(at, """let mut old = None;
        a.with_builder(&mut owner, |v| old = Some(v.state.total));
        """ + at, "E0521")
    reject(at, """let first = a.builder(&mut owner);
        let second = b.builder(&mut owner);
        std::mem::swap(first.state, second.state);
        """ + at, "E0499")

    # A queue helper can name both states. The function's exclusive
    # borrowing token is consumed by the first opening for its duration.
    swap = """
pub fn exchange<'f, L: Layout<'f>>(
    a: &mut Pending<'f, L>, b: &mut Pending<'f, L>, owner: &mut Owner<'f>,
) {
    let (gate, _) = owner.split();
    let left = a.0.open(gate);
    let right = b.0.open(gate);
    std::mem::swap(&mut left.state, &mut right.state);
}
"""
    build("work", work + swap, "E0499")
    build("work", work + swap.replace(".state", ".block"), "E0499")
    build("work", work + """
pub fn exchange_scoped<'f, L: Layout<'f>>(a: &mut Pending<'f, L>, b: &mut Pending<'f, L>) {
    a.0.visit(|x| b.0.visit(|y| std::mem::swap(&mut x.state, &mut y.state)));
}
""", "E0521")

    # Keep both exclusive borrows but drop the visit from the opaque site's
    # capture list. Can a saved local from a previous visit enter another map?
    stale = changed(caller, "a.ret(&mut owner)?;",
                    'let old = a.builder(&mut owner).state.get("step").unwrap(); a.ret(&mut owner)?;')
    stale = changed(stale, "let mut b = queue.pop_front().unwrap();",
                    'let mut b = queue.pop_front().unwrap(); b.builder(&mut owner).state.set("step", old);')
    build("caller", stale, "E0499")
    build("package", changed(package, "use<'w, F>", "use<F>"))
    build("graph", graph)
    build("work", changed(work, "use<'w, 'f, L>", "use<'f, L>"))
    build("caller", stale)
    bad = sp.run([out / "caller"], text=True, capture_output=True)
    if not bad.returncode or "wrong path" not in bad.stderr:
        sys.exit(f"expected graph audit failure, got {bad}")
    print("uncaptured visit allowed a stale setter input, independent audit rejected the trace")

    # A loan of just the item lets Rust choose equal lifetimes.
    weak = changed(package, "_: &'w mut F::Gate", "_: &mut F::Gate")
    build("package", weak)
    build("graph", graph)
    build("work", work + swap)
    prefix = "let mut queue = VecDeque::from([b, a]);"
    wrong = changed(caller, prefix, "work::exchange(&mut a, &mut b, &mut owner); " + prefix)
    wrong = changed(wrong, "assert_eq!(state.total.id(), saved);", "")
    wrong = changed(wrong, 'assert_eq!(state.get("last").unwrap().id(), last);', "")
    build("caller", wrong)
    bad = sp.run([out / "caller"], text=True, capture_output=True)
    if not bad.returncode or "wrong path" not in bad.stderr:
        sys.exit(f"expected graph audit failure, got {bad}")
    print("short gate borrow allowed the exchange, independent audit rejected the trace")
