"""Mutate the actual Rust trial, including the two private implementation modules."""
from pathlib import Path
import json
import subprocess as sp
import sys
import tempfile

tc = "+" + (sys.argv[1] if len(sys.argv) > 1 else "1.96.0")
messages = sp.check_output(["cargo", tc, "build", "--locked", "--example", "issuance",
                            "--message-format=json"], text=True)
guard, = (file for row in map(json.loads, messages.splitlines())
          if row["reason"] == "compiler-artifact" and row["target"]["name"] == "generativity"
          for file in row["filenames"] if file.endswith(".rlib"))
compiler = ["rustc", tc, "--edition=2024", "--extern", "generativity=" + guard]
source = Path("examples/issuance")
files = {p.stem: p.read_text() for p in source.glob("*.rs")}

# File, unique expression, substitute, expected error. Preserve one clean control.
reject = [
    ("origin", "assert_ne!(left.value(), right.value());", "std::mem::swap(left, right);", "lifetime"),
    ("discovery", "let first = a.int_add(x, x);", "let first = a.int_add(y, x);", "E0716"),
    ("discovery", "b.extract(record, Field::<1>)", "b.extract(record, Field::<2>)", "E0277"),
    ("op", "self.insert(Extract(record, field))", "self.insert(Extract(record, Field::<0>))", "E0308"),
    ("op", "op.1.shape(), [op.0.operand()]", "op.0.shape(), [op.0.operand()]", "E0308"),
    ("op", "self.insert(Store(matched.current(), addr))", "self.insert(Store(addr.pointer, addr))", "E0308"),
    ("fold", "let reused = w.with_rule(pair, |q| q.left());",
     "let reused = w.with_rule(pair, |q| { let _ = invoke(pair, |_| q.left()); Answer(None, PhantomData) });", "lifetime"),
    ("fold", "ByteAction::Left => Path::Reused(x)", "ByteAction::Left => Path::Inserted(x)", "E0308"),
    ("fold", "let typed = w.external(pair, b)?;", "let typed = w.external(pair, two)?;", "E0308"),
    ("fold", "ByteAction::Constant(a.wrapping_add(b))", "ByteAction::Constant(u64::from(a))", "E0308"),
    ("fold", "self.insert_pair(pair)", "self.insert_pair(pair).value()", "E0308"),
    ("main", "let mut graph = Graph::new()?;",
     "let _ = fold::Answer::<Bits<8>>(None, std::marker::PhantomData); let mut graph = Graph::new()?;", "E0603"),
    ("op", "op.to, [op.input", "op.input.shape(), [op.input", "E0308"),
    ("op", "Ok(self.insert(Truncate { input, to }).value())", "Ok(input)", "E0308"),
    ("op", "op.0.0.shape().mask()", "op.0.0.shape()", "E0308"),
    ("op", "op.0.view,", "op.0.pointer.shape(),", "E0308"),
    ("op", "self.insert(Extract(record, field))", "self.insert(Parameter(Bits::<64>))", "E0308"),
    ("op", "self.insert(Add(Pair(x, y)))", "x", "E0308"),
    ("op", "self.insert(Store(x, addr))", "self.insert(Store(addr.pointer, addr))", "E0308"),
    ("op", "self.insert(Load(addr))", "self.insert(Load(addr), Bits::<8>)", "E0061"),
    ("op", "self.insert(Load(addr))", "super::arena::Inserted(addr.pointer, std::marker::PhantomData)", "E0603"),
    ("op", "store_args(_op.0,_op.1)", "store_args(_op.1,_op.0)", "E0308"),
    ("op", "self.insert(Add(Pair(x, y)))", "self.insert(Equal(Pair(x, y)))", "E0308"),
    ("op", "self.insert(Add(Pair(x, y)))", "self.insert(Parameter(x.shape()))", "E0308"),
    ("op", "self.insert(Parameter(shape)).value()",
     "{ let p = self.insert(Parameter(shape)); let _ = p.instruction(); p.value() }", "E0599"),
    ("op", "self.insert(Load(addr))", "self.insert(Load(addr)).value()", "E0308"),
    ("main", "let low = b.trunc_to", "let low: Local<'_, Bits<64>> = b.trunc_to", "E0308"),
    ("main", "b.int_add(old, field)", "b.int_add(old, scalar)", "E0308"),
    ("main", "b.store(next, address)", "b.store(scalar, address)", "E0308"),
    ("main", "saved.instruction(),", "saved.value(),", "E0599"),
    ("main", "let old = load.value();", "let old = load.instruction();", "E0308"),
    ("main", "let mask = Pair::admit", "let mask: Local<'_, Scalable<Bits<32>>> = Pair::admit", "E0308"),
    ("main", "let dynamic = repeat", "b.int_add(wide, input); let dynamic = repeat", "E0277"),
    ("main", "let small = b.trunc_to", "let small: Local<'_, Bits<11>> = b.trunc_to", "E0308"),
    ("main", "let saved = twice(w, byte).save();",
     "let saved = Graph::new()?.visit(|other| twice(other, byte).save());", "E0521"),
    ("main", "let mut foreign = Graph::new()?;",
     "let _escape = moved.visit(|w| w.parameter(Bits::<8>)); let mut foreign = Graph::new()?;", "lifetime"),
]

# Valid Rust that must fail the behavioural assertions. Same access as the real primitive.
accept = [
    ("origin", "assert_ne!(left.value(), right.value());",
     "std::mem::swap(&mut left.0, &mut right.0);", "ordered insertions"),
    ("origin", "let (a, b) = chain(writer, x);", "let (b, a) = chain(writer, x);", "ordered insertions"),
    ("discovery", "first.instruction(),", "second.instruction(),", "exact producer"),
    ("arena", "Ok(Local(id, PhantomData))",
     "Ok(Local(Id(Key { index: 0, ..id.0 }, id.1, PhantomData), PhantomData))", "assertion"),
    ("fold", "ByteAction::Left => Path::Reused(x)", "ByteAction::Left => Path::Reused(y)", "selected old instruction result"),
    ("fold", "a.wrapping_add(b)", "a.wrapping_sub(b)", "wrapping fold"),
    ("fold", "Ok(Outcome(Path::Reused(x)))", "Ok(Outcome(Path::Reused(pair.current())))", "assertion"),
    ("main", "b.int_add(x, x).value()", "{ let _ = b.int_add(x, x); x }", "wrong same-type result"),
    ("op", "[value.operand(), dest.pointer.operand()]",
     "[dest.pointer.operand(), value.operand()]", "pointer role"),
    ("op", "[op.0.operand()], F::INDEX", "[op.0.operand()], 0", "selector"),
    ("arena", "code: op.code().map(|arg| arg.0.index),",
     "code: match op.code().map(|arg| arg.0.index) { Code::Add(xs) => Code::Equal(xs), other => other },", "Equal"),
    ("arena", "index: edit.rows,", "index: edit.rows.saturating_sub(1),", "assertion"),
    ("arena", "user: key.index,", "user: key.index.saturating_sub(1),", "occurrences"),
    ("arena", "                ordinal,\n", "                ordinal: ordinal + 1,\n", "occurrences"),
]


def run(tmp):
    rust = [*compiler, str(tmp/"main.rs"), "-o", str(tmp/"trial")]
    for name, body in files.items():
        (tmp/f"{name}.rs").write_text(body)
    sp.run([*rust, "-Dwarnings"], check=True)
    sp.run([tmp/"trial"], check=True)
    for case in reject + accept:
        name, before, after, expected = case
        src = files[name]
        assert src.count(before) == 1, (name, before)
        path = tmp/f"{name}.rs"
        path.write_text(src.replace(before, after))
        if case in reject:
            p = sp.run([*rust, "--emit=metadata", "--error-format=json"], text=True, capture_output=True)
            errors = [x for x in map(json.loads, p.stderr.splitlines()) if x["level"] == "error"]
            def correct(e):
                if expected == "lifetime":
                    return "lifetime may not live long enough" in e["message"]
                return (e.get("code") or {}).get("code") == expected
            assert p.returncode and any(map(correct, errors)), (before, expected, [(e.get("code"), e["message"]) for e in errors])
            print("rejected", name, before.strip(), expected, flush=True)
        else:
            sp.run([*rust, "-Awarnings"], check=True)
            p = sp.run([tmp/"trial"], text=True, capture_output=True)
            assert p.returncode and expected in p.stderr, (before, p.stderr)
            print("compiled, caught by behaviour", name, before.strip(), flush=True)
        path.write_text(src)


def interrupted(tmp):
    (tmp/"main.rs").write_text(Path("interrupt_issuer.rs").read_text())
    for after, cond in [
        ("let mut edit = Pending {", None),
        ("                ordinal,\n            });", "ordinal == 0"),
        ("                ordinal,\n            });", "ordinal == 1"),
        ("edit.graph.rows.push(row);", "true"),
    ]:
        src = files["arena"]
        assert src.count(after) == 1
        replace = ("crate::interrupt();\n" + after if cond is None
                   else after + f"\nif {cond} {{ crate::interrupt(); }}")
        (tmp/"arena.rs").write_text(src.replace(after, replace))
        sp.run([*compiler, "-Adead_code", "-Dunused_imports",
                str(tmp/"main.rs"), "-o", str(tmp/"interrupt")], check=True)
        p = sp.run([tmp/"interrupt"], capture_output=True, text=True)
        assert not p.returncode and "deliberate interruption" in p.stderr, p.stderr
        print("recovered", after.strip().splitlines()[0], cond)


with tempfile.TemporaryDirectory() as tmp:
    run(Path(tmp))
    interrupted(Path(tmp))
