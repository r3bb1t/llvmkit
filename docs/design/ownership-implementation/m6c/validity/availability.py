"""Check actual import, use sites and widths with both crates built together."""
from pathlib import Path
import tempfile
import subprocess as sp
import sys
sys.dont_write_bytecode = True
from check import TOOLCHAIN, link, compiler
from edges import modules, samples

with tempfile.TemporaryDirectory() as output:
    tmp = Path(output)
    sp.run(["rustc", TOOLCHAIN, "-V"], check=True)
    lib = link("llvmkit-asmparser", "llvmkit-ir")
    exe = tmp / "probe"
    sp.run(compiler("inspect.rs", exe, *lib), check=True)
    read = sp.run([exe], input=modules(), check=True, capture_output=True, text=True)
    good = set("normal_edge callbr_edge callbr_indirect parallel_loop nested pointer_index "
               "pointer_nominal plain_pointer dynamic_width".split())
    bad = set("normal_bypass normal_wrong_input unwind unwind_phi callbr_bypass".split())
    other = dict(parallel_value="already has an entry", parallel_missing="incoming entries",
                 parallel_case="duplicate case", nominal="DefinedWithWrongType",
                 address_space="DefinedWithWrongType", nested_index="invalid indices",
                 array_extract="invalid indices", struct_index="invalid getelementptr",
                 struct_variable="invalid getelementptr", wrong_width="DefinedWithWrongType")
    rows = dict(row.split(" ", 1) for row in read.stdout.splitlines())
    assert rows.keys() == good | bad | other.keys() == dict(samples()).keys()
    for case, outcome in rows.items():
        if case in good:
            assert outcome == "accepted", (case, outcome)
        elif case in bad:
            assert outcome.startswith("verify ") and "UseBeforeDef" in outcome, (case, outcome)
        else:
            assert outcome.startswith("parse ") and other[case] in outcome, (case, outcome)
    again = sp.run([exe], input=read.stderr, text=True, capture_output=True, check=True)
    assert set(again.stdout.splitlines()) == {key+" accepted" for key in good}, again.stdout
    print(len(rows), "fixtures,", len(good), "round trips,", len(bad),
          "dominance refusals,", len(other), "parse refusals")
    for args in [[], ["--cfg", "raw"]]:
        sp.run(compiler("imported.rs", exe, *lib, *args), check=True)
        result = sp.check_output([exe], text=True)
        assert ("raw ID swap" in result) == bool(args)
        print(result.strip())
    for tag, error in [("cross", "E0521"), ("escape", "lifetime may not live long enough")]:
        result = sp.run(compiler("imported.rs", exe, *lib, "--cfg", tag, "--emit=metadata"),
                        text=True, capture_output=True)
        assert result.returncode and error in result.stderr, result.stderr
        print(tag, "rejected")
