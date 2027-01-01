"""Lightweight editor checks on the actual downstream Rust crate."""
from pathlib import Path
import os
import sys
import tempfile
from lab import HERE,prepare,sync

sys.path.insert(0,str(HERE.parent/"emission"))
import editor


def validate(needle,labels):
    if "edge =" in needle:
        assert {"keys","call"}<=labels
        assert not {"use_var","params","state","ret","assign"}&labels
    elif "int_add(a, x)" in needle:
        assert {"br","br_call","switch","int_add","params","ret","resolve","use_var"}<=labels
        assert not {"seal","terminate_prepared","current","group","operands","publisher"}&labels
    else:
        assert {"at","function","target","plain","seal","shortcut"}<=labels
        assert not {"int_add","switch","ret","br_call"}&labels


def inspect():
    editor.inspect("client",[
        ("hover","let join = s.target","join"),
        ("hover","let edge = join.call","edge"),
        ("hover","let x = b.use_var(w.x)","x"),
        ("hover","let first = b.int_add(a, x)","first"),
        ("hover","let inherited = b.resolve(m)","inherited"),
        ("completion","let edge = join.call","join."),
        ("completion","let first = b.int_add(a, x)","b."),
        ("completion","let join = s.target","s."),
    ],validate)


def run(tmp):
    lab,env=sync(tmp)
    os.environ["CARGO_TARGET_DIR"]=env["CARGO_TARGET_DIR"]
    editor.run(lab,inspect)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        prepare(tmp)
        run(tmp)
