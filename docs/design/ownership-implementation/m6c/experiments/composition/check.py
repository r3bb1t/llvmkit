"""Run one integrated program and mutate isolated copies of both sides of its API."""

import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

root = Path(__file__).resolve().parent
src = root / "src"
tc = "+" + sys.argv[1]
sp.run(["rustc", tc, "-V"], check=True)
build = sp.check_output([
    "cargo", tc, "build", "--locked", "--message-format=json-render-diagnostics",
], text=True, cwd=root)
artifacts = [row for row in map(json.loads, build.splitlines())
             if row.get("reason") == "compiler-artifact"]
libs = {row["target"]["name"]: Path(path)
        for row in artifacts for path in row["filenames"] if path.endswith(".rlib")}
exe = next(row["executable"] for row in artifacts if row.get("executable"))
sp.run([exe], check=True)


def change(source, old, new):
    if source.count(old) != 1:
        raise ValueError(f"expected a single match for {old!r}")
    return source.replace(old, new)


def inline(name, children):
    code = (src / (name + ".rs")).read_text()
    for module, content in children.items():
        code = change(code, f"mod {module};", "mod " + module + " {\n" + content + "\n}")
    return code


graph = inline("ir", {s: inline("ir/" + s, {}) for s in ("analysis", "arms", "output")})
lib = inline("lib", dict(ir=graph, **{s: inline(s, {}) for s in ("owner", "package", "build")}))
client = inline("main", {s: inline(s, {}) for s in ("frontend", "translator", "pass")})
rejections = []


def compile_source(source, *, library=False, diagnostic=None, link=False, altered=False):
    args = ["rustc", tc, "--edition=2024", "--out-dir", tmp,
            "--crate-name", "composition" if library else "caller",
            "--crate-type", "rlib" if library else "bin"]
    for folder in sorted({Path(f).parent for row in artifacts for f in row["filenames"]
                          if f.endswith((".rlib", ".so", ".dll", ".dylib"))}):
        args += ["-L", f"dependency={folder}"]
    for dep in (["generativity", "llvmkit_asmparser"] if library else ["composition"]):
        path = tmp / "libcomposition.rlib" if altered else libs[dep]
        args += ["--extern", f"{dep}={path}"]
    if not link:
        args += ["--emit=metadata"]
    if not diagnostic:
        args += ["-Dwarnings"]
    proc = sp.run(args + ["-"], input=source, text=True, capture_output=True, timeout=120)
    if diagnostic:
        if not proc.returncode or diagnostic not in proc.stderr:
            sys.exit(f"expected {diagnostic}, received {proc.stderr}")
        rejections.append(diagnostic)
    elif proc.returncode:
        sys.exit(proc.stderr)


def reject(label, old, new, diagnostic, *, internal=False):
    source = lib if internal else client
    print("reject", label, flush=True)
    compile_source(change(source, old, new), library=internal, diagnostic=diagnostic)


with tempfile.TemporaryDirectory() as folder:
    tmp = Path(folder)
    # Positives ensure that a missing import or invalid assembly of the
    # in-memory crates cannot make a negative control pass by accident.
    compile_source(lib, library=True)
    compile_source(client)
    reject("wrong return type", "end.ret(result);", "let c = end.parts().block.positive(result); end.ret(c);", "E0308")
    reject("reuse terminated builder", "end.ret(result);", "end.ret(result); end.ret(result);", "E0382")
    reject("typed ID as operand", "block.int_add(*state.slot, five)", "block.int_add(saved, five)", "E0308")
    reject("constant as branch condition", "let c = block.positive(state.get(0).ok_or(\"missing local\")?);",
           "let c = block.constant(1);", "E0308")
    reject("split with only a move (inferred)", "let mut b = entry.into_builder(&mut draft);",
           """let mut b = entry.into_builder(&mut draft);
           let v = b.parts();
           let c = v.block.constant(1);
           let test = b.parts().block.positive(c);
           let _ = b.cond_br(test, NewBlock::sealed(), NewBlock::sealed());""", "E0308")
    reject("split with explicit arms", "let mut b = entry.into_builder(&mut draft);",
           """let mut b = entry.into_builder(&mut draft);
           let c = b.parts().block.constant(1);
           let test = b.parts().block.positive(c);
           let _ = b.cond_br::<NewBlock,NewBlock>(test, NewBlock::sealed(), NewBlock::sealed());""", "E0277")
    reject("borrowed destination after seal", "b.br(join.incoming((y,)));",
           """let send = join.incoming((y,));
           drop(b);
           let _ = join.seal(&mut draft);
           drop(send);""", "E0505")
    reject("target after seal", "finish(draft, saved, expected)",
           "drop(join); finish(draft, saved, expected)", "E0382")
    reject("late edge into fixed child", "b.br(join.incoming((y,)));",
           "b.br(next.incoming((y,)));", "E0599")
    reject("operand in ID slot", "state.set(0, y);", "state.set(0, y); self.saved = Some(y);", "E0308")
    reject("escape through the caller", "let mut first = Translator::new();",
           """let _leak = Start::scope(|s| s);
           let mut first = Translator::new();""", "lifetime may not live long enough")
    queue = "self.todo.extend([(yes, left), (no, right)]);"
    reject("ordinary sibling transfer", queue, """
        let (mut left, mut right) = (left,right);
        let x = left.builder(draft).state.get(0).unwrap();
        right.builder(draft).state.set(0,x);
    """ + queue, "E0499")
    reject("scoped sibling transfer", queue, """
        let (mut left, mut right) = (left,right);
        let mut old = None;
        left.with_builder(draft,|v| old = v.state.get(0));
        right.with_builder(draft,|v| v.state.set(0,old.unwrap()));
    """ + queue, "E0521")
    reject("cross owned jobs", "pub struct Translator(Owned<App>);", """
        pub struct Translator(Owned<App>);
        fn cross(a:&mut Translator,b:&Translator) {
            a.0.visit(|x| b.0.read(|y| x.saved = y.saved));
        }""", "E0521")
    reject("leaked inspection", "let mut plans = m.inspect(candidates);",
           """let held = m.inspect(|module| module.adds().next());
           drop(held);
           let mut plans = m.inspect(candidates);""", "lifetime may not live long enough")
    reject("observation across incompatible write", "assert_eq!(m.apply(first)?, Edit::Applied);",
           """let held = m.observe(saved).unwrap();
           assert_eq!(m.apply(first)?, Edit::Applied);
           let _ = held.result();""", "E0502")
    reject("plan with forged replacement", "let before = m.to_string();",
           "let _ = Plan { from:saved, to:saved }; let before = m.to_string();", "E0451")
    reject("using unfinished draft for a pass", "let module = draft.finish()",
           "let _ = draft.adds(); let module = draft.finish()", "E0599")
    reject("swap child state in queue", "let (left, right) = L::split",
           "let (right, left) = L::split", "lifetime may not live long enough", internal=True)
    reject("swap places in graph", "(a, b)\n    }\n}", "(b, a)\n    }\n}",
           "lifetime may not live long enough", internal=True)
    reject("copy active graph", "let (gate, graph) = draft.parts();",
           "let (gate, graph) = draft.parts(); let _: Graph<'f> = graph.clone();", "E0599", internal=True)
    reject("swap records through storage", "let (a, b) = run(ready.0, Route::new(), Route::new());",
           """let (mut a, mut b) = run(ready.0, Route::new(), Route::new());
           std::mem::swap(&mut a.state, &mut b.state);""", "E0609", internal=True)
    reject("swap true and false successors", "End::Cond(test.id(), on_true, on_false)",
           "End::Cond(test.id(), on_false, on_true)", "E0308", internal=True)
    forged = "End::Cond(test.id(), Arm(on_false.edge(), PhantomData), Arm(on_true.edge(), PhantomData))"
    reject("retag raw destinations", "End::Cond(test.id(), on_true, on_false)",
           forged, "E0423", internal=True)
    print(len(rejections), "expected compiler rejections")

    # A deliberately incorrect implementation at the point where exact
    # site types become labels. Legal LLVM IR, wrong source semantics.
    original = "End::Cond(test.id(), on_true, on_false)"
    fault = 'std::env::args().nth(1).as_deref() == Some("missing-definition")'
    weak = change(lib, original, f"if {fault} {{ {original} }} else {{ {forged} }}")
    weak = change(weak, "Arm<'f, Side>(Edge<'f>, Exact<Side>);",
                  "Arm<'f, Side>(pub(super) Edge<'f>, pub(super) Exact<Side>);")
    # A separate mode drops the comparison defining a branch condition
    # inside the candidate. Keep the original module available for a read.
    weak = change(weak, "candidate.rewrite(plan);", "candidate.rewrite(plan); if " + fault +
                  " { candidate.0.retain(|r| !matches!(r, Record::Positive(..))); }")
    apply = "assert_eq!(m.apply(first)?, Edit::Applied);"
    trial = change(client, apply, "if " + fault + """ {
        let error = m.apply(first).expect_err("missing definition accepted");
        assert_eq!(before, m.to_string());
        assert!(m.observe(saved).is_some());
        check(&m);
        println!("original preserved, candidate rejected: {error}");
        return Ok(Report { before:before.clone(), after:before, cases:inputs.len(), edits:0 });
    }
    """ + apply)
    compile_source(weak, library=True, link=True)
    compile_source(trial, altered=True, link=True)
    bad = sp.run([tmp / "caller"], text=True, capture_output=True)
    if not bad.returncode or "assertion" not in bad.stderr or "input " not in bad.stderr:
        sys.exit(f"expected semantic failure, got {bad}")
    print("reversing raw labels passed verification and failed the semantic comparison")
    recovery = sp.run([tmp / "caller", "missing-definition"], text=True, capture_output=True)
    if recovery.returncode or recovery.stdout.count("original preserved") != 4:
        sys.exit(f"expected rejection without publication, got {recovery}")
    print(recovery.stdout.splitlines()[0])
