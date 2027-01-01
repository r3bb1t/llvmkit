"""Run downstream owners, paired controls and counterexamples on one toolchain."""
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from oracle import check_tools, verify


def run(toolchain, lexical):
    tc = "+" + toolchain
    sp.run(["rustc", tc, "-V"], check=True)
    check_tools()
    selection = [] if lexical else ["--no-default-features"]
    cargo = sp.run(["cargo", tc, "build", "--locked", "--lib", "--examples", *selection,
                    "--message-format=json"], stdout=sp.PIPE, text=True)
    libs = {}
    dirs = set()
    callers = []
    for row in map(json.loads, cargo.stdout.splitlines()):
        if row["reason"] == "compiler-message" and row["target"]["name"] in ["refine","roots"]:
            print(row["message"]["rendered"])
            assert row["message"]["level"] != "warning"
        if row["reason"] != "compiler-artifact":
            continue
        name = row["target"]["name"]
        if name == "refine":
            assert "roots" in row["features"] and "legacy-claim" not in row["features"]
            assert ("lexical" in row["features"]) == lexical
            print("refine features", row["features"])
        for path in row["filenames"]:
            dirs.add(str(Path(path).parent))
            if path.endswith(".rlib"):
                libs[name] = path
        if row["executable"]:
            callers.append(row["executable"])
    cargo.check_returncode()
    assert callers and "refine" in libs
    if not lexical:
        assert "generativity" not in libs
        print("No lexical guard dependency")
    for executable in callers:
        out = sp.check_output([executable], text=True)
        assert out.startswith("; case "), executable
        for item in out.split("; case ")[1:]:
            name, text = item.split("\n", 1)
            verify(name, text)
    flags = ["-Ldependency="+path for path in sorted(dirs)]
    flags.extend(["--extern", "roots="+libs["roots"]])
    with tempfile.TemporaryDirectory() as tmp:
        exe = str(Path(tmp)/"program")
        rust = ["rustc", tc, "--edition=2024", "-Dwarnings", "-o", exe]
        for filename in ["independent.rs","../weak.rs","../../../validity/construction/loans.rs"]:
            sp.run([*rust, filename], check=True)
            sp.run([exe], check=True)
        count = 0
        for spec in sorted(Path("controls").glob("*.json")):
            if spec.stem == "lexical" and not lexical:
                continue
            command = [*rust, str(spec.with_suffix(".rs")), *flags]
            sp.run(command, check=True)
            sp.run([exe], check=True)
            for cfg, (code, needle) in json.loads(spec.read_text()).items():
                r = sp.run([*command,"--cfg",cfg,"--error-format=json"],capture_output=True,text=True)
                errors = [m for m in map(json.loads,r.stderr.splitlines()) if m["level"]=="error"]
                hits = [e for e in errors if (e["code"] or {}).get("code")==code and needle in e["rendered"]]
                assert r.returncode and hits, (cfg, [e["rendered"][:370] for e in errors[:3]])
                print(cfg, code, hits[0]["message"])
                count += 1
        print("Expected rejections",count)


if __name__ == "__main__":
    run(sys.argv[1], "--no-macro" not in sys.argv)
