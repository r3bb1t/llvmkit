"""Actual downstream hovers and completions in the ordinary and scoped caller."""
import sys
from pathlib import Path
here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parents[1] / "emission"))
import editor


def check(needle, labels):
    if "retain" in needle:
        assert {"int_add", "read", "retain", "resolve_ssa", "ret"} <= labels
        assert not {"seal", "state", "writer", "local", "bind"} & labels
    else:
        assert {"scope", "argument"} <= labels
        assert not {"state", "writer", "seal", "block", "read", "clone"} & labels


def run():
    editor.inspect("receipt", [
        ("hover", "let price = b.read", "price"),
        ("hover", "let old = b.retain", "old"),
        ("hover", "let saved = b.resolve_ssa", "saved"),
        ("hover", "let rate = root.var", "rate"),
        ("completion", "let old = b.retain", "b."),
        ("completion", "let arg = graph.argument", "graph."),
    ], check)


if __name__ == "__main__":
    editor.run(here, run)
