"""Combined research harness. The production-only attachment check runs separately."""
from pathlib import Path
import sys
import tempfile
import lab
sys.path.insert(0,str(lab.HERE))
import exercise
import alternatives
import checks
import consumer_lsp


def run(tmp):
    lab.tools()
    for check in (exercise.run,alternatives.run,checks.run,consumer_lsp.run):
        print("Running",check.__module__,flush=True)
        check(tmp)


if __name__=="__main__":
    if not __debug__:
        raise SystemExit("These experiments require Python assertions")
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        lab.prepare(tmp)
        run(tmp)
    print("All mixed controls passed")
