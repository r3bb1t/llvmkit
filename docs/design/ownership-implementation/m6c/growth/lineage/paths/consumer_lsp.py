"""LSP of the downstream app in the actual disposable build."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "emission"))
import editor


def validate(needle, labels):
    assert {"read", "retain", "resolve_ssa", "admit", "reuse", "set", "int_add"} <= labels
    assert not labels.intersection({"seal", "clone", "writer", "local", "lab_follow"})


def inspect():
    editor.inspect("fork", [
        ("hover", "let raw = b.read", "raw"),
        ("hover", "let mut first = Quote", "first"),
        ("hover", "let (_, admitted) = b.admit", "admitted"),
        ("hover", "let earlier = b.reuse", "earlier"),
        ("hover", "let specific = b.retain", "specific"),
        ("completion", "let earlier = b.reuse", "b."),
    ], validate)


if __name__ == "__main__":
    editor.run(Path(sys.argv[1]).resolve(), inspect)
