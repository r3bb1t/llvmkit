"""Run the Revision 3.3 protocol against two revisions that both support At."""

import importlib.util
import sys
from pathlib import Path

if __name__ == "__main__":
    path = Path(__file__).resolve().parents[1] / "ownership-feasibility" / "measure.py"
    spec = importlib.util.spec_from_file_location("feasibility", path)
    driver = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(driver)
    # M4 compared the new position API against a baseline without it.
    # Both sides now run the identical workload, including scoped cases.
    driver.WORKLOADS = tuple((name, name, runs) for _, name, runs in driver.WORKLOADS)
    if "--memory" in sys.argv:
        sys.argv.remove("--memory")
        driver.WORKLOADS = (
            ("acquire", "acquire", 50000),
            ("walk", "walk", 2200),
            ("lookup", "lookup", 2200),
        )
        for _, case, _ in driver.WORKLOADS:
            sys.argv.extend(["--case", case])
    elif "--phases" in sys.argv:
        sys.argv.remove("--phases")
        driver.WORKLOADS = (
            ("lift-drive", "lift-drive", 2400),
            ("lift-verify", "lift-verify", 6000),
            ("clone-before", "clone-before", 1200),
            ("clone-verify", "clone-verify", 3200),
        )
        # These controls produce verified IR but have no fold fixture.
        for _, case, _ in driver.WORKLOADS:
            sys.argv.extend(["--case", case])
    driver.main()
