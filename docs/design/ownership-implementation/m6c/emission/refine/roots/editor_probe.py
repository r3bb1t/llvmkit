"""Probe consumers in the no-TLS workspace with real LSP requests."""
from pathlib import Path
import sys
sys.dont_write_bytecode=True
HERE=Path(__file__).resolve().parent
sys.path.insert(0,str(HERE.parent.parent))
from editor import inspect, run


def check(needle,labels):
    if "f.visit" in needle:
        assert {"visit","try_with_entry","with_entry"} <= labels
        assert "entry" not in labels
    elif "add_function" in needle:
        assert {"add_function","define"} <= labels
    else:
        assert {"int_add","int_mul","id","admit","emitter"} <= labels
        assert "ret_void" not in labels


def probes():
    inspect("outer",[
        ("hover","let mut b = m.add_function","b"),
        ("completion","let mut b = m.add_function","m."),
        ("completion","let v = b.int_add","b."),
        ("hover","let v = b.int_add","v"),
        ("hover","let result = twice","twice"),
    ],check)
    inspect("lexical",[
        ("completion","let mut first = a.add_function","a."),
        ("hover","let mut first = a.add_function","first"),
        ("hover",'let mut first = a.add_function::<Pair>("last")?.entry',"entry"),
        ("hover","let z = first.int_mul","z"),
        ("hover","repeat(&mut a, name)","repeat")
    ],check)
    inspect("movable",[
        ("hover","let mut queue = vec","queue"),
        ("hover","let id = self.function.visit","id"),
        ("hover","let value = update","update"),
        ("hover","let value = update","value"),
        ("completion","Ok(entry.id(value))","entry.")
    ],check)
    inspect("reopen",[
        ("completion","let prior = f.visit","f."),
        ("completion","let a = b.int_add","b."),
        ("hover","let prior = f.visit","prior"),
        ("hover","let a = b.admit","a"),
    ],check)
    inspect("nominal",[
        ("hover","let d = a.declare","d"),
        ("hover","let (local, literal)","local"),
    ])
    inspect("relation",[
        ("hover","let saved = save","saved"),
        ("hover","let (mut e, l, r) = b.admit_pair(&saved).unwrap()","l, r"),
        ("hover","let product = f.visit","product"),
    ])
    inspect("boundary",[
        ("hover","let summed = peer::batch","batch"),
        ("hover","let summed = peer::batch","summed"),
    ])


if __name__=="__main__":
    run(HERE,probes)
