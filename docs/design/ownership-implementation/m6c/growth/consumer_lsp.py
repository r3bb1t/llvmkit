"""Probe the combined caller's completions and hover types over LSP."""
from pathlib import Path
import sys
lab = Path(__file__).resolve().parents[1] / "erasure"
sys.path.insert(0, str(lab.parent / "emission"))
import editor


def check(needle, labels):
    if "closed." in needle:
        assert {"second_line", "ret"} <= labels
        assert labels.isdisjoint({"close_inputs", "visit", "begin"})
    elif "code." in needle:
        assert {"visit", "begin", "close_inputs"} <= labels
        assert labels.isdisjoint({"second_line", "ret"})
    elif "add." in needle:
        assert {"recognized_add_zero", "custom_substitution", "lhs", "rhs"} <= labels
    else:
        assert {"add", "delta"} <= labels
        assert labels.isdisjoint({"ret", "seal_block", "switch_to_block"})


def run():
    editor.inspect("billing", [
        ("hover", "let delta = out.", "delta"),
        ("hover", "let totals = code.begin", "totals"),
        ("hover", "let mut closed = invoice.code.close_inputs", "closed"),
        ("completion", "let delta = out.delta", "out."),
        ("completion", "let totals = code.begin", "code."),
        ("completion", "let second = closed.second_line", "closed."),
        ("completion", "Custom(add.custom_substitution(add.lhs()", "add."),
    ], check)


editor.run(lab, run)
