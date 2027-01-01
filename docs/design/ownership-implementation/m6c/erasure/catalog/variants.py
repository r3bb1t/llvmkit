"""Compare four layouts of the same twenty regular operations in isolated crates."""
from pathlib import Path
from shutil import copyfile, copytree
from statistics import median
from time import perf_counter
from urllib.parse import unquote, urlparse
import json
import os
import re
import subprocess as sp
import sys
import tempfile

root = Path(__file__).resolve().parent
instructions = (root / "src/instruction.rs").read_text()
regular = (root / "src/ir_builder.rs").read_text()
forms = {name:(bound, "T" if out=="Same" else "bool")
         for name,bound,out in re.findall(r"form!\((\w+), (\w+), (\w+),", (root/"src/operator.rs").read_text())}
rows = re.findall(r"^            (\w+) (\w+) (\w+);$", instructions, re.M)
assert len(rows)==20 and len(forms)==7
modes = ["plain", "hybrid", "macro", "generated"]
cargo = ["cargo", "+1.96.0"]
check = ["check", "--locked", "--example", "client"]


def plain_source():
    # Expand once while preparing the fixture. rustc sees only ordinary items.
    names = ", ".join(op for op,_,_ in rows)
    items = "".join(f"""pub(crate) struct {op};
impl sealed::Known for {op} {{}}
impl Operation for {op} {{
    type Class = {family};
    const CODE: Opcode = Opcode::{op};
}}
""" for op,family,_ in rows)
    cases = "".join(f"Self::{op} => <{op} as Operation>::Class::CONTRACT,\n" for op,_,_ in rows)
    return f"""#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opcode {{ {names} }}
{items}
impl Opcode {{
    pub(crate) fn contract(self) -> Contract {{
        match self {{
            {cases}
        }}
    }}
}}
"""


def macro_methods():
    rules = "".join(f"""    ($op:ident {name} $method:ident) => {{
        one!($op $method {bound} {result});
    }};
""" for name,(bound,result) in forms.items())
    return """
macro_rules! one {
    ($op:ident $method:ident $bound:ident $out:ident) => {
        #[doc = concat!("Emit ", stringify!($op), " with matching operands.")]
        pub fn $method<T: $bound>(&mut self, x: Operand<'g,T>, y: Operand<'g,T>) -> Operand<'g,$out> {
            self.emit::<$op,T>(x,y,Default::default())
        }
    };
}
macro_rules! select_method {
""" + rules + """
}
macro_rules! methods {
    ($($op:ident $family:ident $method:ident;)+) => {
        impl<'g> Builder<'g> {
            $(select_method!($op $family $method);)+
        }
    };
}
operations!(methods);
"""


def prepare(path, mode):
    for directory in ("src", "examples"):
        copytree(root/directory, path/directory)
    for name in ("Cargo.toml", "Cargo.lock"):
        copyfile(root/name, path/name)
    src = path/"src"
    if mode in ("plain", "generated"):
        lib = src/"lib.rs"
        lib.write_text(lib.read_text().replace("#[macro_use]\n",""))
        replacement = plain_source()
        if mode == "generated":
            copyfile(root/"build_variant.rs", path/"build.rs")
            (path/"ops.def").write_text("".join(
                " ".join((op,family,name,*forms[family]))+"\n" for op,family,name in rows))
            replacement = 'include!(concat!(env!("OUT_DIR"),"/instruction.rs"));'
        (src/"instruction.rs").write_text(instructions[:instructions.index("// Kept")] +
            replacement + instructions[instructions.index("operations!(identify);")+len("operations!(identify);"):])
    if mode in ("macro", "generated"):
        ending = (macro_methods() if mode == "macro"
                  else '\ninclude!(concat!(env!("OUT_DIR"),"/methods.rs"));\n')
        (src/"ir_builder.rs").write_text(regular[:regular.index("    // Regular methods begin.")]+"}\n"+ending)
    if mode == "generated":
        return path/"ops.def", "Sub Wrapping", "Sub Simple", "Sub Floating"
    if mode == "plain":
        return (src/"instruction.rs", "Class = Wrapping;\n    const CODE: Opcode = Opcode::Sub",
                "Class = Simple;\n    const CODE: Opcode = Opcode::Sub",
                "Class = Floating;\n    const CODE: Opcode = Opcode::Sub")
    return src/"instruction.rs", "Sub Wrapping", "Sub Simple", "Sub Floating"


def compile_at(path, args, fail=False):
    start = perf_counter()
    p = sp.run([*cargo,*args], cwd=path, env={**os.environ,"CARGO_TARGET_DIR":str(path/"target")},
               capture_output=True, text=True)
    elapsed = round(1000*(perf_counter()-start))
    if not fail:
        assert not p.returncode, p.stderr
        return elapsed
    diags = [m["message"] for m in map(json.loads, p.stdout.splitlines())
             if m.get("reason")=="compiler-message" and m["message"]["level"]=="error"]
    if not p.returncode:
        return "accepted"
    assert diags, p.stderr
    d = diags[0]
    span = next(s for s in d["spans"] if s["is_primary"])
    pattern = r"--> ([^\n]+)|::: ([^\n]+)"
    notes = ["".join(t).split(":")[0].split("/")[-1] for t in re.findall(pattern, d["rendered"])]
    return f'{d["code"]["code"]} {span["file_name"]}:{span["line_start"]} {d["message"]} {notes}'


def faults(path, change):
    client = path/"examples/client.rs"
    text = client.read_text()
    for old,new,code in [
            ("b.int_add(x, y)", "b.int_add(x, f)", "E0308"),
            ("b.int_add(x, y)", "b.int_add(f, f)", "E0277"),
            ("Wrap { nsw: true }", "Exact { exact: true }", "E0308")]:
        assert text.count(old)==1
        client.write_text(text.replace(old,new))
        diag = compile_at(path, [*check,"--message-format=json"], True)
        print("consumer",new,diag)
        assert diag.startswith(code+" examples/client.rs")
    client.write_text(text)
    file,old,_,new = change
    source = file.read_text()
    assert source.count(old)==1
    replacement = source.replace(old,new)
    if file.name=="ops.def":
        replacement = replacement.replace("Sub Floating int_sub Integer","Sub Floating int_sub Float")
    file.write_text(replacement)
    result = compile_at(path, [*check,"--message-format=json"], True)
    print("incorrect family assigned to Sub",result)
    assert result.startswith("E0277") if path.name in ("plain","hybrid") else result=="accepted"
    client.write_text(text.replace("let sum =", "let _ = b.int_sub(x,y);\n        let sum ="))
    result = compile_at(path, [*check,"--message-format=json"], True)
    print("with independent int_sub caller",result)
    assert "E0277" in result


def editor_trial(path):
    sys.path.insert(0, str(root.parents[1]/"emission"))
    import editor
    def probes():
        needle = "let sum = b.int_add(x, y);"
        def validate(_, labels):
            assert {method for _,_,method in rows} <= labels and "emit" not in labels
        editor.inspect("client", [
            ("completion", needle, "b."),
            ("hover",needle,"sum"),
            ("hover",needle,"int_add"),
            ("hover","let test = b.int_eq","test")],validate)
        file = path/"examples/client.rs"
        src = file.read_text()
        before = src[:src.index(needle)+needle.index("int_add")+1]
        doc = dict(uri=file.as_uri())
        args = dict(textDocument=doc, position=dict(line=before.count("\n"), character=len(before.split("\n")[-1])))
        defs = editor.call("textDocument/definition",args)
        assert defs, path
        for loc in defs:
            destination = Path(unquote(urlparse(loc["uri"]).path))
            line = loc["range"]["start"]["line"]
            print("definition", destination.relative_to(path), line+1,
                  destination.read_text().splitlines()[line].strip()[:100])
        refs = editor.call("textDocument/references",dict(**args,context={"includeDeclaration":False}))
        print("external references", len([loc for loc in refs if loc["uri"]==doc["uri"]]))
        errors = [d for d in editor.call("textDocument/diagnostic",dict(textDocument=doc))["items"]
                  if d.get("severity")==1]
        print("diagnostic errors", len(errors))
        assert not errors, errors[:1]
    editor.run(path, probes)


def run(task):
    times = {m:[] for m in modes}
    for i in range(5 if task=="timings" else 1):
        for mode in modes[i%4:]+modes[:i%4]:
            with tempfile.TemporaryDirectory() as tmp:
                path = Path(tmp)/mode
                change = prepare(path,mode)
                print(mode,flush=True)
                if task=="timings":
                    cold = compile_at(path,check)
                    warm = compile_at(path,check)
                    file,old,new,_ = change
                    before = file.read_text()
                    assert before.count(old)==1
                    file.write_text(before.replace(old,new))
                    changed = compile_at(path,check)
                    times[mode].append((cold,warm,changed))
                    print("cold warm changed",cold,warm,changed,flush=True)
                else:
                    compile_at(path,["run","--locked","--example","client"])
                    if task=="editor":
                        sp.run([sys.executable,__file__,"probe",str(path)],check=True,
                               env={**os.environ,"CARGO_TARGET_DIR":str(path/"target")})
                    elif task=="faults":
                        faults(path,change)
                    else:
                        raise ValueError(task)
    if task=="timings":
        for mode,rows_ms in times.items():
            print(mode,"median [min,max] ms",*(f"{median(c)} [{min(c)},{max(c)}]" for c in zip(*rows_ms)))


if __name__ == "__main__":
    if sys.argv[1]=="probe":
        editor_trial(Path(sys.argv[2]))
    else:
        run(sys.argv[1])
