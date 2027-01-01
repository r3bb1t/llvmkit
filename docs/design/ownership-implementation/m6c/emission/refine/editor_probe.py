"""Exercise the real editor using the previous stdio client."""
from pathlib import Path
import sys
sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from editor import run, inspect


def check(needle, labels):
    if "array_gep" in needle:
        assert {"field_gep", "array_gep", "load", "store", "alloca"} <= labels
    elif "intermediate" in needle:
        assert {"int_add", "int_mul", "fneg"} <= labels
        assert not labels.intersection({"ret", "ret_void", "params", "entry"})
    elif "let a = e." in needle:
        assert {"int_add", "int_mul"} <= labels
        assert not labels.intersection({"ret", "fneg", "emitter", "load", "store", "params"})
    elif "ret_void" in needle:
        assert "ret_void" in labels and "ret" not in labels
    else:
        assert {"params", "ret", "int_add", "emitter"} <= labels and "ret_void" not in labels


def probes():
    inspect("helpers", [
        ("completion", "let intermediate = e.int_add", "e."),
        ("completion", "let a = e.int_add", "e."),
        ("completion", "let c = entry.int_add", "entry."),
        ("hover", "let b = arithmetic", "arithmetic"),
        ("hover", "let a = concrete", "concrete"),
        ("hover", "let b = arithmetic", "b"),
        ("hover", "let folded = entry.int_add", "int_add"),
    ], check)
    inspect("records", [
        ("completion", "\n    let row = entry.array_gep", "entry."),
        ("hover", "offset: RecordFields::HEADER.then", "then"),
        ("hover", "\n    let rows = entry.alloca", "rows"),
        ("hover", "\n    let row = entry.array_gep", "row"),
        ("hover", "\n    let offset = entry.field_gep", "offset"),
        ("hover", "\n    let counters = entry.field_gep", "counters"),
        ("hover", "\n    let result = entry.load", "result"),
    ], check)
    inspect("width", [
        ("hover", "let wide = entry.zext_to", "wide"),
        ("hover", "let (mut e, left, right)", "left"),
        ("hover", "let product = sequence(&mut e, left", "product"),
        ("hover", "let result = e.low_word", "result"),
    ])
    inspect("session", [
        ("hover", "let sum = left.int_add", "sum"),
        ("hover", "state.record(left.id", "id"),
        ("hover", "let saved = entry.admit", "saved"),
        ("hover", "let c = b.admit", "c"),
    ])
    inspect("errors", [
        ("hover", "f.try_with_entry", "try_with_entry"),
        ("hover", "let f = storage.resume", "f"),
    ])
    inspect("signature",[
        ("hover", "let f = module.add_function","add_function"),
        ("hover", "let mut entry = f.entry(cx)", "entry"),
        ("hover", "let result = entry.int_add", "result"),
        ("hover", "let value = entry.fneg","value"),
        ("hover", "let pending = m.declare","pending"),
        ("completion", "entry.ret_void()", "entry."),
    ], check)


if __name__=="__main__":
    run(HERE, probes)
