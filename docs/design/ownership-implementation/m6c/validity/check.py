"""Cross-check D17 notes against this checkout and run standalone callers."""
from collections import Counter
import json
from pathlib import Path
import re
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[4]
SRC = REPO / "crates/llvmkit-ir/src"
TOOLCHAIN = "+" + (sys.argv[1] if len(sys.argv) > 1 else "1.96.0")


def coverage():
    source = (SRC / "error.rs").read_text().split("pub enum VerifierRule {", 1)[1]
    declared = re.findall(r"^    (\w+),$", source.split("\n}", 1)[0], re.M)
    rows = (HERE / "rules.md").read_text().splitlines()
    entries = [line for line in rows if line.startswith("| [`")]
    names = [line.split("`")[1] for line in entries]
    assert names == declared and len(names) == len(set(names)) == 119
    locations = [(i, s.split("//")[0]) for i, s in
                 enumerate((SRC / "verifier.rs").read_text().splitlines(), 1)]
    definitions = (SRC / "error.rs").read_text().splitlines()
    counts = Counter()
    sites = 0
    for name, row in zip(names, entries):
        counts[row.split("|")[2].strip()] += 1
        assert definitions[int(re.search(r"error.rs#L(\d+)", row)[1])-1].strip() == name + ","
        actual = [i for i, line in locations for _ in re.finditer(r"VerifierRule::"+name+r"\b", line)]
        assert actual and list(map(int, re.findall(r"verifier.rs#L(\d+)", row))) == actual, name
        sites += len(actual)
    assert counts == Counter(T=61, V=36, I=11, G=10, R=1)
    print("Categories", len(names), "references", sites, counts)


def link(package, *also):
    raw = sp.check_output(["cargo", TOOLCHAIN, "build", "--locked", "--quiet",
                           "--lib", "-p", package, "--message-format=json"], cwd=REPO, text=True)
    records = [r for r in map(json.loads, raw.splitlines()) if r["reason"] == "compiler-artifact"]
    flags = []
    for crate in (package, *also):
        name = crate.replace("-", "_")
        lib, = [f for r in records if r["target"]["name"] == name
                for f in r["filenames"] if f.endswith(".rlib")]
        flags.extend(["--extern", name+"="+lib])
    dirs = sorted({Path(f).parent for r in records for f in r["filenames"]})
    return [*flags, *["-Ldependency="+str(d) for d in dirs]]


def compiler(source, output, *args):
    return ["rustc", TOOLCHAIN, "--edition=2024", "-Dwarnings", str(HERE / source),
            *args, "-o", str(output)]


def routes(out):
    binary = out / "routes"
    sp.run(compiler("routes.rs", binary, *link("llvmkit-ir")), check=True)
    result = sp.run([binary], text=True, capture_output=True, check=True)
    expected = dict(matching="Ok(())", replacement="ModuleFlagInvalidRequirement",
                    open="ModuleFlagInvalidRequirement", opposite="ModuleFlagInvalidRequirement",
                    malformed="ModuleFlagInvalidOperandCount", repeated="ModuleFlagDuplicateId",
                    tail_ok="Ok(())", tail_gap="MustTailCallNotInTailPosition",
                    tail_wrong="MustTailCallResultNotReturned", scoped_gap="Ok(())",
                    switch_ok="Ok(())", switch_repeat="DuplicateSwitchCase",
                    switch_to_entry="EntryBlockHasPredecessors", switch_value="SwitchCaseNotIntegerConstant",
                    physical="Ok(())", logical_first="Ok(())", logical_last="Ok(())", logical_generic="Ok(())")
    verdicts = dict(line.split(": ", 1) for line in result.stderr.splitlines())
    assert verdicts.pop("ordinary add") == "Ok(())"
    assert "IllegalInsertionPosition" in verdicts.pop("scoped admission")
    assert set(expected) == set(verdicts)
    for k, wanted in expected.items():
        assert wanted in verdicts[k], (k, verdicts[k])
    modules = dict(piece.split("\n", 1) for piece in result.stdout.split("; case ")[1:])
    assert modules.keys() == expected.keys()
    for k in ["logical_first", "logical_last", "logical_generic"]:
        assert "alloca i32" in modules[k]
        assert '!"require-logical-pointer", i32 1' in modules[k]
    assert "add i32" in modules["tail_gap"]
    assert "add i32" not in modules["scoped_gap"]
    print("Observed", len(expected), "construction cases")


if __name__ == "__main__":
    sp.run(["rustc", TOOLCHAIN, "--version"], check=True)
    coverage()
    with tempfile.TemporaryDirectory() as work:
        routes(Path(work))
