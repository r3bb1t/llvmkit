"""Exercise the real editor using the previous stdio client."""
from pathlib import Path
import sys
sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from editor import run, inspect


def check(needle, labels):
    if "intermediate" in needle:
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
    inspect("width", [
        ("hover", "let wide = entry.zext_to", "wide"),
        ("hover", "let (mut e, left, right)", "left"),
        ("hover", "let product = sequence(&mut e, left", "product"),
        ("hover", "let result = e.low_word", "result"),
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
