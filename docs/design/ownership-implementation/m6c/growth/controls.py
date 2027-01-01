"""Temporary downstream caller mutations. See ../erasure/UPSTREAM.md."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
from replay import LAB, execute


def main(tmp):
    log = sp.check_output(["cargo", "+1.96.0", "build", "--locked", "--example", "billing",
                           "--message-format=json"], text=True, cwd=LAB)
    libs = {msg["target"]["name"]: Path(f) for msg in map(json.loads, log.splitlines())
            if msg["reason"] == "compiler-artifact" for f in msg["filenames"] if f.endswith(".rlib")}
    app = tmp / "billing.rs"
    shutil.copy(LAB / "examples/billing.rs", app)
    shutil.copytree(LAB / "examples/billing", tmp / "billing")
    core = tmp / "billing/engine.rs"
    folder = tmp / "billing/laws.rs"
    exe = tmp / "trial"
    cmd = ["rustc", "+1.96.0", "--edition=2024", "-Ldependency=" + str(libs["precision"].parent),
           str(app), "--error-format=json", "-o", str(exe)]
    for name in ["precision", "llvmkit_ir"]:
        cmd.extend(["--extern", f"{name}={libs[name]}"])
    env = dict(os.environ, CARGO_MANIFEST_DIR=str(LAB), CARGO_PKG_NAME="precision")

    def trial(label, changes, errors=(), expected=None, mode="library"):
        original = {file: file.read_text() for file, _, _ in changes}
        for path, old, new in changes:
            text = path.read_text()
            assert text.count(old) == 1, old
            path.write_text(text.replace(old, new))
        p = sp.run(cmd + (["--emit=metadata"] if errors else []), cwd=LAB, env=env,
                   text=True, capture_output=True)
        for file, source in original.items():
            file.write_text(source)
        if errors:
            diagnostics = [msg for msg in map(json.loads, p.stderr.splitlines())
                           if msg.get("level") == "error"]
            hits = [msg for msg in diagnostics if (msg.get("code") or {}).get("code") in errors
                    or any(s.startswith("lifetime ") and s in msg["message"] for s in errors)]
            assert p.returncode and hits, (label, p.stderr[:1600])
            print(label, (hits[0].get("code") or {}).get("code"), hits[0]["message"], flush=True)
        else:
            assert p.returncode == 0, (label, p.stderr[:1800])
            ir = sp.check_output([exe, mode, "37", "43"])
            execute(label, ir, expected)

    trial("unmodified", [], expected=[(1, 89), (2, 94)])
    trial("promote observation", [(app, "let first = code.first_line(rule)?;",
          "let _ = engine::Settled(_edge_price); let first = code.first_line(rule)?;")], ["E0603"])
    trial("early settled read", [(app, "code.observe().first_incoming()", "code.second_line()")], ["E0599"])
    trial("reuse consumed block", [(app, "closed.ret(&invoice.totals, second)?;",
          "closed.ret(&invoice.totals, second)?; let _ = closed.second_line();")], ["E0382"])
    trial("clone authority", [(app, "let mut peer = Program::start()?;", "let mut peer = job.code.clone();")], ["E0599"])
    trial("mismatched field", [(core, "out.typed_store(first_line.0, self.slot)?;",
          "out.typed_store(4i64, self.slot)?;")], ["E0277", "E0271"])
    trial("escape exact term", [(app, "job.resume(1)?;",
          "let _saved = job.code.visit(&mut job.totals, |out| Ok(out.delta()))?; job.resume(1)?;")],
          ["lifetime may not live long enough", "E0521"])
    trial("nested point mix", [(app, "let before = peer.snapshot();", """
        let peer_item = peer.first_line(rule)?;
        let mut other = peer.begin(&peer_item, 41, 41)?;
        peer.visit(&mut other, |left| {
            job.code.visit(&mut job.totals, |right| right.add(left.delta()))
        })?;
        let before = peer.snapshot();""")], ["E0521", "lifetime may not live long enough"])
    trial("custom promoted to recognized", [(app, "Fold::Custom(add.custom_substitution(add.lhs()))",
          "Fold::Recognized(add.custom_substitution(add.lhs()))")], ["E0308"])
    trial("replay recognized at second request", [(app, "impl Policy for Rules {", """
        fn replay<'a,'b>(first:Add<'a>, _second:Add<'b>) -> Fold<'b> {
            Fold::Recognized(first.recognized_add_zero().unwrap())
        }
        impl Policy for Rules {""")], ["lifetime may not live long enough"])
    # These are deliberate faults in the evidence issuer, not legitimate consumer actions.
    trial("believe current edge", [(core, "let source = b.use_int_var(self.rate)?.id();",
          "let source = self.seen.first;")], expected=[(1, 89), (2, 93)])
    trial("ignore law premise", [(folder, "self.zero_rhs.then(|| Recognized(self.lhs()))",
          "Some(Recognized(self.lhs()))")], expected=[(1, 88), (2, 93)])
    trial("repeat committed step", [(app, "invoice.done += 1;", ""),
          (app, "assert_eq!(invoice.done, 2);", "assert_eq!(invoice.done, 1);")],
          expected=[(1, 90), (2, 96)], mode="interrupt")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        main(Path(work))
