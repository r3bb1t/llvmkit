"""Run the retained-position studies in one disposable workspace."""
from pathlib import Path
import sys
import tempfile
import lab

# Historical studies prepend their own script directories. Prefer this
# study's clients when any short module names coincide.
sys.path.insert(0,str(lab.HERE))
import chain
import consumer_lsp
import controls
import exercise
import mutants
import prefix
import stress


if __name__=="__main__":
    if not __debug__:
        raise SystemExit("These experiments require Python assertions.")
    lab.tools()
    with tempfile.TemporaryDirectory() as work:
        tmp=Path(work)
        lab.prepare(tmp)
        for check in (exercise.check,stress.run,controls.run,mutants.run,chain.run,
                      prefix.run,consumer_lsp.run):
            print("Running",check.__module__,flush=True)
            check(tmp)
    print("Combined retained-position suite passed")
