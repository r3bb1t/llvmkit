"""Use the existing LSP transport on the external crate with private-copy dependencies."""
import os
from pathlib import Path
import sys
import tempfile
from lab import HERE, prepare, sync

sys.path.insert(0,str(HERE.parent/"emission"))
import editor


def validate(needle,labels):
    if "twice" in needle:
        assert {"int_add","use_var","peek","inspect","assign"}<=labels
        assert not {"ret","seal_mid","late_edge","apply","current","open"}.intersection(labels)
    elif "ret_first" in needle:
        assert {"first","second","ret_first","seal_mid"}<=labels
        assert not {"key","publish","int_add"}.intersection(labels)
    else:
        assert {"ret","emitter"}<=labels
        assert not {"first","second","ret_first"}.intersection(labels)


def inspect():
    editor.inspect("client",[
        ("hover","let x = p.first().use_var","x"),
        ("hover","let mut compute = p.first()","compute"),
        ("hover","let twice = compute.int_add","twice"),
        ("hover","let mut main = p.ret_first","main"),
        ("completion","let twice = compute.int_add","compute."),
        ("completion","let mut main = p.ret_first","p."),
        ("completion","main.ret(final_value)","main."),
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
