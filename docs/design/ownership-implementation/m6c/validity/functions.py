"""Reproduce the *observed* gaps at fc1573be, including their positive controls."""
from pathlib import Path
import tempfile
import subprocess as sp
import sys
sys.dont_write_bytecode = True
from check import TOOLCHAIN, link, compiler


def chunks(text):
    return dict(p.split("\n", 1) for p in text.split("; case ")[1:])


def run(tmp, name, *args, data=None):
    cmd = compiler(name + ".rs", tmp / "probe", *args)
    sp.run(cmd, check=True)
    return sp.run([tmp / "probe"], input=data, capture_output=True, text=True, check=True)


def main(tmp):
    sp.run(["rustc", TOOLCHAIN, "-V"], check=True)
    lib = link("llvmkit-ir")
    cfg = run(tmp, "../experiments/function-config/current", *lib)
    body = run(tmp, "lifecycle", *lib)
    inputs = cfg.stdout + body.stdout
    ir = chunks(inputs)
    assert "ArgumentIndexOutOfRange" in cfg.stderr and "@lookup" not in ir["missing"]
    assert cfg.stderr.count("verify=Ok(())") == 7 and cfg.stderr.count("build=Ok(())") == 6
    statuses = dict(line.split(" ", 1) for line in body.stderr.splitlines())
    assert "MissingTerminator" in statuses.pop("abandoned")
    assert len(statuses) == 18 and all(s == "Ok(())" for s in statuses.values())
    assert "call i32 @f()" in ir["forward"] and "declare i32 @f()" in ir["forward"]
    assert "declare internal" in ir["internal"]
    assert "ret i32 7" in ir["repaired"] and "define internal" in ir["repaired"]
    parsed = run(tmp, "inspect", *link("llvmkit-asmparser"), data=inputs)
    out = chunks(parsed.stderr)
    results = dict(s.split(" ", 1) for s in parsed.stdout.splitlines())
    assert len(results) == 22 and results.keys() == ir.keys()
    refused = dict(internal="invalid linkage for function declaration",
                   weak_body="invalid linkage for function definition",
                   abandoned="instruction opcode")
    flags = dict(integer="i32 noalias", both="i32 signext zeroext",
                 vararg="fastcc i32", common="common", appending="appending")
    for case, flag in flags.items():
        bad_link = case in ("common", "appending")
        for key in [case, "edit_" + case] + ([case + "_body"] if bad_link else []):
            assert flag in ir[key]
            if bad_link:
                refused[key] = "invalid function linkage type"
            else:
                assert flag in out[key]
                if case == "vararg":
                    assert "..." in out[key]
    for key, result in results.items():
        if key in refused:
            assert result.startswith("parse ") and refused[key] in result, (key, result)
        else:
            assert result == "accepted", (key, result)
    print(len(results), "snapshots,", len(refused), "parser refusals")
    assert "Whole bound fields" in run(tmp, "binding", "--cfg", "raw").stdout
    run(tmp, "binding")
    expected = dict(ordinal="E0308", same="E0521", after="E0521",
                    choice="E0521", integer="E0599")
    for tag, code in expected.items():
        cmd = compiler("binding.rs", tmp / tag, "--cfg", tag, "--emit=metadata")
        result = sp.run(cmd, text=True, capture_output=True)
        assert result.returncode and code in result.stderr, (tag, result.stderr)
    print(len(expected), "Rust rejections plus a raw substitution")
    reached = run(tmp, "completion").stdout.strip()
    assert reached == "105 states, 45 ready, 1260 transitions, 566 refusals", reached
    print(reached)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        main(Path(work))
