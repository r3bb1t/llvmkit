#!/usr/bin/env python3
"""Run checked-in LLVM opt/FileCheck tests with the original directives."""

import argparse
from pathlib import Path
import re
import shlex
import subprocess
import sys


FIXTURES = Path(__file__).resolve().with_name("upstream")


def commands(fixture):
    source = fixture.read_text(encoding="utf-8")
    directives = re.findall(r"^;\s*RUN:\s*(.+)$", source, re.MULTILINE)
    if not directives:
        raise ValueError(f"{fixture}: missing RUN directive")
    for directive in directives:
        tokens = shlex.split(directive)
        if tokens.count("|") != 1:
            raise ValueError(f"{fixture}: unsupported RUN directive: {directive}")
        pipe = tokens.index("|")
        if tokens[0] != "opt" or tokens[pipe + 1 : pipe + 2] != ["FileCheck"]:
            raise ValueError(f"{fixture}: unsupported RUN directive: {directive}")
        yield directive, tokens[1:pipe], tokens[pipe + 2 :]


def run_case(optimizer, filecheck, fixture, optimize_args, check_args):
    optimize_args = list(optimize_args)
    source = b""
    stderr = subprocess.PIPE
    if "2>&1" in optimize_args:
        if optimize_args.pop() != "2>&1":
            raise ValueError("expected 2>&1 at the end of the opt invocation")
        stderr = subprocess.STDOUT
    if "<" in optimize_args:
        redirect = optimize_args.index("<")
        if optimize_args[redirect + 1 : redirect + 2] != ["%s"]:
            raise ValueError("expected < %s in the opt invocation")
        del optimize_args[redirect : redirect + 2]
        source = fixture.read_bytes()
    optimized = subprocess.run(
        [optimizer, *[arg.replace("%s", str(fixture)) for arg in optimize_args]],
        input=source,
        stdout=subprocess.PIPE,
        stderr=stderr,
        check=False,
    )
    if optimized.returncode:
        return b"optimizer failed\n" + optimized.stdout + (optimized.stderr or b"")
    checked = subprocess.run(
        [filecheck, *[arg.replace("%s", str(fixture)) for arg in check_args]],
        input=optimized.stdout,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        check=False,
    )
    if checked.returncode:
        return checked.stdout
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--optimizer", required=True, help="llvmkit adapter or LLVM reference opt")
    parser.add_argument("--filecheck", default="FileCheck", help="LLVM FileCheck executable")
    parser.add_argument("fixtures", nargs="*", help="fixture paths relative to tests/upstream")
    options = parser.parse_args()
    fixtures = (
        [FIXTURES / path for path in options.fixtures]
        if options.fixtures
        else sorted(FIXTURES.rglob("*.ll"))
    )
    if not fixtures:
        parser.error("no upstream fixtures selected")

    failures = 0
    cases = 0
    for fixture in fixtures:
        for directive, optimize_args, check_args in commands(fixture):
            output = run_case(options.optimizer, options.filecheck, fixture, optimize_args, check_args)
            cases += 1
            if output is None:
                print(f"PASS {fixture.relative_to(FIXTURES)} — {directive}", flush=True)
                continue
            print(f"FAIL {fixture.relative_to(FIXTURES)} — {directive}", flush=True)
            sys.stdout.buffer.write(output)
            sys.stdout.buffer.flush()
            failures += 1
    print(f"{cases - failures} passed, {failures} failed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
