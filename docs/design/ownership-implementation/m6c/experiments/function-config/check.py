"""Reproduce the Rust observations. Run in the workspace with the desired toolchain."""

import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

here = Path(__file__).resolve().parent


def compiler():
    sp.run(["rustc", "-Vv"], check=True)
    records = sp.check_output([
        "cargo", "build", "--locked", "--quiet", "--lib", "-p", "llvmkit-ir",
        "--message-format=json",
    ], cwd=here.parents[5], text=True)
    artifacts = [a for a in map(json.loads, records.splitlines())
                 if a["reason"] == "compiler-artifact"]
    library, = [f for a in artifacts if a["target"]["name"] == "llvmkit_ir"
                for f in a["filenames"] if f.endswith(".rlib")]
    cmd = ["rustc", "--edition=2024", "-Dwarnings", "--extern", f"llvmkit_ir={library}"]
    for folder in sorted({Path(f).parent for a in artifacts for f in a["filenames"]}):
        cmd.extend(["-L", f"dependency={folder}"])
    return cmd


def change(source, before, after):
    if source.count(before) != 1:
        raise ValueError(f"expected a unique insertion point for {before!r}")
    return source.replace(before, after)


def run(cmd, tmp, name, source, out):
    exe = Path(tmp) / name
    sp.run(cmd + ["-o", exe, "-"], text=True, input=source, check=True)
    result = sp.check_output([exe], text=True)
    sections = result.split("; case ")[1:]
    if not sections:
        raise ValueError(f"{name} printed no modules")
    for section in sections:
        case, ir = section.split("\n", 1)
        if name == "misrouted":
            case = name
        (out / f"{case}.ll").write_text(ir)


def check(cmd, tmp, name, code, source, place="// CLIENT"):
    text = change(source, place, code[0] + "\n" + place)
    r = sp.run(cmd + ["--emit=metadata", "--out-dir", tmp, "--error-format=json", "-"],
               text=True, input=text, capture_output=True)
    errors = [d for d in map(json.loads, r.stderr.splitlines())
              if d.get("level") == "error" and d.get("code")]
    actual = [d["code"]["code"] for d in errors]
    expected = code[1]
    if (expected is None and r.returncode) or (
        expected and (not r.returncode or expected not in actual)
    ):
        raise SystemExit(f"{name} disagreed with {expected!r}\n{r.stderr}")
    print(name, actual or "compiled")


client = {
    "integer noalias": ("let (_, i) = cfg.params_mut(); i.no_alias();", "E0599"),
    "pointer extension": (
        "let (p, _) = cfg.params_mut(); p.set_extension(Extension::Zero);", "E0599"),
    "third parameter": ("let (_, _, _) = cfg.params_mut();", "E0308"),
    "scoped integer noalias": ("cfg.with_params(|(_, i)| i.no_alias());", "E0599"),
    "escaping view": (
        "let mut p = None; cfg.with_params(|(a, _)| p = Some(a)); "
        "if let Some(a) = p { a.no_alias(); }", "E0521"),
    "variadic fastcc": (
        'let _ = FunctionConfig::<Lookup, Variadic>::external("f").fastcc();', "E0599"),
    "common linkage": ('let _ = FunctionConfig::<Lookup>::new("f", Linkage::Common);', "E0308"),
    "appending linkage": (
        'let _ = FunctionConfig::<Lookup>::new("f", Linkage::Appending);', "E0308"),
    "reused parameter": (
        "let (_, i) = cfg.params_mut(); i.set_extension(Extension::Zero); "
        "i.set_extension(Extension::Sign);", "E0382"),
    "fresh view can update the one choice": (
        "cfg.params_mut().1.set_extension(Extension::Zero); "
        "cfg.params_mut().1.set_extension(Extension::Sign);", None),
    "live view at publication": (
        "let (p, _) = cfg.params_mut(); emit(&mut module, cfg)?; p.no_alias();", "E0505"),
    "two live parameter loans": (
        "let (a, _) = cfg.params_mut(); let (b, _) = cfg.params_mut(); "
        'a.name("a"); b.name("b");', "E0499"),
    "misleading identifiers": (
        'let (index, data) = cfg.params_mut(); index.no_alias(); data.name("data");', None),
}
internal = {
    "swap same-type slots": ("std::mem::swap(&mut a.fields.0, &mut a.fields.1);", "E0308"),
    "swap same-type attributes": (
        "std::mem::swap(&mut a.fields.0.options, &mut a.fields.1.options);", "E0308"),
    "same slot in another configuration": (
        "std::mem::swap(&mut a.fields.0.options, &mut b.fields.0.options);", None),
    "two extensions": (
        "f.fields.1.options = (IntOptions::<1>::Sign, IntOptions::<1>::Zero);", "E0308"),
    "wrong integer attribute": ("f.fields.1.options = PtrOptions::<1>::NoAlias;", "E0308"),
    "variadic fastcc internally": ("v.convention = FixedCC::Fast;", "E0308"),
    "global-only linkage internally": ("f.linkage = Linkage::Appending;", "E0308"),
}


def main():
    if len(sys.argv) != 2:
        raise SystemExit("Pass a new directory for the emitted .ll files")
    out = Path(sys.argv[1])
    out.mkdir()
    cmd = compiler()
    src = (here / "shape.rs").read_text()
    with tempfile.TemporaryDirectory() as tmp:
        run(cmd, tmp, "current", (here / "current.rs").read_text(), out)
        run(cmd, tmp, "direct_call", (here / "direct_call.rs").read_text(), out)
        run(cmd, tmp, "shape", src, out)
        wrong = change(src, "param_attribute(0, Flag::NO_ALIAS)",
                       "param_attribute(1, Flag::NO_ALIAS)")
        wrong = change(wrong, "assert_eq!(ordinary, expected);", "assert_ne!(ordinary, expected);")
        run(cmd, tmp, "misrouted", wrong, out)
        for name, (body, error) in client.items():
            setup = 'let mut cfg = FunctionConfig::<Lookup>::external("f"); configure(&mut cfg); '
            check(cmd, tmp, name, (setup + body, error), src)
        for name, (body, error) in internal.items():
            function = """#[allow(dead_code, unused_variables)]
            fn substitution(a: &mut FunctionConfig<fn(Ptr, Ptr)>,
                            b: &mut FunctionConfig<fn(Ptr, Ptr)>,
                            f: &mut FunctionConfig<Lookup>,
                            v: &mut FunctionConfig<Lookup, Variadic>) {""" + body + "}"
            check(cmd, tmp, name, (function, error), src, "// INTERNAL")
    print("Inspect the IR with upstream LLVM in", out)


if __name__ == "__main__":
    main()
