"""Compile temporary downstream mutations using the actual disposable artifacts."""
import json
from pathlib import Path
import subprocess as sp
import tempfile
from prepare import HERE
from cases import execute


def check(lab, env):
    data = sp.check_output(["cargo", "+1.96.0", "build", "--locked", "--example", "fork",
                            "--message-format=json"], text=True, cwd=lab, env=env)
    libs = {msg["target"]["name"]: Path(f) for msg in map(json.loads, data.splitlines())
            if msg["reason"] == "compiler-artifact" for f in msg["filenames"] if f.endswith(".rlib")}
    fork = (HERE / "examples/fork.rs").read_text()
    manual = (HERE / "examples/manual.rs").read_text()
    with tempfile.TemporaryDirectory() as work:
        source, binary = Path(work) / "app.rs", Path(work) / "app"
        cmd = ["rustc", "+1.96.0", "--edition=2024", "-Ldependency=" + str(libs["lineage"].parent),
               str(source), "--error-format=json", "-o", str(binary)]
        for name in ("lineage", "llvmkit_ir"):
            cmd += ["--extern", f"{name}={libs[name]}"]

        def trial(label, text, errors=(), price=5):
            source.write_text(text)
            p = sp.run(cmd + (["--emit=metadata"] if errors else []), text=True, capture_output=True, env=env)
            if errors:
                msgs = [m for m in map(json.loads, p.stderr.splitlines()) if m.get("level") == "error"]
                hits = [m for m in msgs if (m.get("code") or {}).get("code") in errors
                        or m["message"] in errors]
                assert p.returncode and hits, (label, p.stderr[:1700])
                print(label, (hits[0].get("code") or {}).get("code"), hits[0]["message"])
            else:
                assert not p.returncode, p.stderr[:1400]
                out = sp.check_output([binary, "small-first"], stderr=sp.PIPE)
                execute(label, out, [(1, price), (2, 9)])

        def after(anchor, extra):
            assert fork.count(anchor) == 1
            return fork.replace(anchor, anchor + "\n" + extra)

        trial("positive control", fork)
        start = "let mut d = begin()?;"
        first = "let first = d.jobs.pop().unwrap();"
        proof = "let (_, admitted) = b.admit(work.quote.before)?;"
        trial("duplicate owner", after(start, "let _ = d.ir.clone();"), ["E0599"])
        trial("restore state", after(start, "let _ = d.ir.state.clone();"), ["E0616"])
        trial("recover bare graph", after(start, "let _ = &mut d.ir.module;"), ["E0616"])
        trial("duplicate attachment", after(start, """
            let plain = Plain::declare()?;
            let _first = plain.with_ssa();
            let _second = plain.with_ssa();"""), ["E0382"])
        trial("two writers", after(first, """
            bind_graph!(a = &mut d.ir);
            bind_graph!(z = &mut d.ir);
            let _ = a.block(first.at)?;
            let _ = z.block(first.at)?;"""), ["E0499"])
        trial("return local", after(first, """
            let _ = d.ir.scope(|r| r.block(first.at)?.read(d.rate))?;"""),
            ["lifetime may not live long enough", "E0521", "E0515"])
        trial("use after branch", after("b.br(d.join)?;", "b.read(d.rate)?;"), ["E0382"])
        trial("binding as capture", after(proof, "b.resolve_ssa(d.rate)?;"), ["E0308"])
        trial("proof as operand", after(proof, "b.increment(admitted)?;"), ["E0308"])
        trial("capture as proof", after(proof, "b.reuse(work.quote.before)?;"), ["E0308"])
        trial("forge proof", after(proof, "let _ = AtBlock(admitted);"), ["E0423"])
        trial("wrong incoming shape", manual.replace("call((sent,))", "call((44i64,))"),
              ["E0277", "E0271", "E0308"])
        # The second assignment is legal IR. It is the driver's mistake to dispatch
        # two different plans for one still-open path when only one was intended.
        trial("same open destination scheduled twice", after("let saved = assign(&mut d, &first)?;", """
            let mut conflict = first.clone();
            conflict.quote.adjustments = vec![Fee::Double];
            let _ = assign(&mut d, &conflict)?;"""), price=6)
