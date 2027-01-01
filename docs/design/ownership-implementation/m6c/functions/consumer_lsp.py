"""Capabilities of owned blocks, temporary emitters and retained points."""
from pathlib import Path
import sys
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "emission"))
import editor


def validate(needle, labels):
    shared = {"read", "set", "load", "add", "call", "argument"}
    if "step.call" in needle:
        assert shared | {"br", "ret", "if_zero"} <= labels
    elif "let value" in needle:
        assert shared <= labels
        assert not {"ret", "br", "if_zero"}.intersection(labels)
    else:
        assert {"emit", "ret"} <= labels
        assert not {"clone", "add", "read"}.intersection(labels)
    assert not {"open", "local", "writer"}.intersection(labels)


def inspect():
    editor.inspect("frontend", [
        ("hover","let target = g.target","target"),
        ("hover","let recursive = step.call","recursive"),
        ("completion","let recursive = step.call","step."),
    ],validate)
    editor.inspect("incremental",[
        ("hover","let (p, [left, right])","left"),
        ("hover","let mut first = x.emit","first"),
        ("completion","let input = x.emit","x."),
        ("completion","let value = x.emit(p)?.call","x.emit(p)?."),
    ],validate)


editor.run(HERE,inspect)
