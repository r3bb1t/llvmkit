"""Mutate real external callers only in a temporary directory."""
import json
from pathlib import Path
import subprocess as sp
import tempfile
from cases import HERE, execute, check_tools


def run(tmp):
    log = sp.check_output(["cargo", "+1.96.0", "build", "--locked", "--example", "receipt",
                           "--message-format=json"], text=True, cwd=HERE)
    libs = {msg["target"]["name"]: Path(f) for msg in map(json.loads, log.splitlines())
            if msg["reason"] == "compiler-artifact" for f in msg["filenames"] if f.endswith(".rlib")}
    app, exe = tmp / "caller.rs", tmp / "caller"
    cmd = ["rustc", "+1.96.0", "--edition=2024", "-Ldependency=" + str(libs["lineage"].parent),
           str(app), "--error-format=json", "-o", str(exe)]
    for name in ("lineage", "llvmkit_ir"):
        cmd += ["--extern", f"{name}={libs[name]}"]
    receipt = (HERE / "examples/receipt.rs").read_text()
    nested = (HERE / "examples/nested.rs").read_text()

    def trial(label, source, errors=(), expected=None, mode="distinct"):
        app.write_text(source)
        p = sp.run(cmd + (["--emit=metadata"] if errors else []), text=True, capture_output=True)
        if errors:
            diagnostics = [msg for msg in map(json.loads, p.stderr.splitlines())
                           if msg.get("level") == "error"]
            hits = [msg for msg in diagnostics if (msg.get("code") or {}).get("code") in errors
                    or msg["message"] in errors]
            assert p.returncode and hits, (label, p.stderr[:1800])
            print(label, (hits[0].get("code") or {}).get("code"), hits[0]["message"], flush=True)
        else:
            assert not p.returncode, (label, p.stderr[:1800])
            ir = sp.check_output([exe, mode], stderr=sp.PIPE)
            execute(label, ir, expected)

    def at(needle, insertion):
        assert receipt.count(needle) == 1
        return receipt.replace(needle, needle + "\n" + insertion)

    correct = [(1, 86), (2, 89)]
    trial("unmodified", receipt, expected=correct)
    graph = "let mut graph = Graph::new()?;"
    saved = "let old = b.retain(price)?;"
    peer = "let peer_job = begin(&mut peer)?;"
    trial("clone authority", at(graph, "let _ = graph.clone();"), ["E0599"])
    trial("copy private writer", at(graph, "let _ = graph.state.clone();"), ["E0616"])
    trial("extract original", at(saved, "let _ = old.original;"), ["E0616"])
    trial("promote provisional", at(saved, "let _ = price.id();"), ["E0599"])
    trial("definition as value", at(saved, "b.increment(old)?;"), ["E0308"])
    trial("variable as value", at(saved, "b.increment(rate)?;"), ["E0308"])
    trial("ID as operand", at("let current = b.read(job.rate)?;", "b.increment(arg)?;"), ["E0308"])
    trial("consumed block", at("p.br(bill)?;", "p.read(rate)?;"), ["E0382"])
    trial("reopen while local escapes", at(saved, "root.block(bill)?.increment(price)?;"),
          ["E0499"])
    trial("return local", at(peer, "let _ = owner.scope(|r| r.block(job.bill)?.read(job.rate))?;"),
          ["lifetime may not live long enough", "E0521", "E0515"])
    both = """{
        bind_graph!(a = &mut owner);
        bind_graph!(z = &mut peer);
        let mut left = a.block(job.bill)?;
        let mut right = z.block(peer_job.bill)?;
        let x = left.read(job.rate)?;
        let y = right.read(peer_job.rate)?;
        left.increment(x)?;
        right.increment(y)?;
    }"""
    trial("two independent roots", at(peer, both), expected=correct)
    trial("crossing roots", at(peer, both.replace("right.increment(y)", "right.increment(x)")),
          ["E0716", "E0521", "E0597"])
    trial("forget visitor", at(peer, """owner.scope(|g| {
        std::mem::forget(g.block(job.bill)?);
        Ok(())
    })?;"""), expected=correct)
    replace = "let previous = b.resolve_ssa(job.old)?.value;"
    assert receipt.count(replace) == 1
    trial("wrong binding", receipt.replace(replace, "let previous = b.read(job.rate)?;"),
          expected=[(1, 45), (2, 48)])
    assert nested.count("b.set(s.next, a)?;") == 1
    trial("wrong loop transfer", nested.replace("b.set(s.next, a)?;", "b.set(s.next, z)?;"),
          expected=[(1, 3), (2, 22), (3, 51)], mode="late")


if __name__ == "__main__":
    check_tools()
    with tempfile.TemporaryDirectory() as work:
        run(Path(work))
