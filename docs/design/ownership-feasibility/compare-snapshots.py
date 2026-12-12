"""Compare all trybuild failures with the baseline without rewriting snapshots."""

import difflib
from pathlib import Path
import re
import sys


EXPECTED = {
    "address_space_past_24_bits": "E0080",
    "extract_value_empty_indices": "E0080",
    "folder_typed_wrong_width": "E0308",
    "lanes_zero": "E0080",
    "len_zero_static_len": "E0080",
    "schema_name_empty": "E0080",
}

CASE = re.compile(r"^test tests/compile_fail/(.+?)\.rs(?: \[[^\]\n]+\])? \.\.\. (\w+)", re.M)
DIAGNOSTICS = re.compile(
    r"EXPECTED:\n┈+\n(.*?)\n┈+\s*ACTUAL OUTPUT:\n┈+\n(.*?)\n┈+", re.S
)


def unexpected(path, *, candidate):
    log = Path(path).read_text()
    harnesses = dict(re.findall(
        r"(?m)^test (\w+_compile_fail) \.\.\. (ok|FAILED)$", log,
    ))
    expected = {
        "handler_compile_fail": "ok",
        "memory_read_compile_fail": "ok",
        "typestate_compile_fail": "FAILED",
    }
    if candidate:
        expected["analysis_provider_compile_fail"] = "ok"
    summary = (
        f"test result: FAILED. {len(expected) - 1} passed; 1 failed; "
        "0 ignored; 0 measured; 0 filtered out;"
    )
    if harnesses != expected or summary not in log:
        raise ValueError(f"{path} has unexpected trybuild harness results")
    # libtest may print several concurrent harness timers between trybuild's
    # fixture name and its result. Leave the diagnostic blocks untouched.
    log = re.sub(
        r"(?m)^(test tests/[^\n]+?\.\.\. )(?:test \w+ has been running for over \d+ seconds\n)+",
        r"\1", log,
    )
    matches = list(CASE.finditer(log))
    failures = {}
    for index, match in enumerate(matches):
        name, result = match.groups()
        if result == "ok":
            continue
        end = matches[index + 1].start() if index + 1 < len(matches) else len(log)
        values = DIAGNOSTICS.search(log, match.end(), end)
        if result != "mismatch" or not values:
            raise ValueError(f"{path}: {name} has unexpected status {result}")
        failures[name] = values.groups()
    return len(matches), failures


def additions(expected, actual):
    # Compare each case with its own checked-in snapshot first. Line numbers
    # in the code under test can change between revisions.
    return [
        row[2:] for row in difflib.ndiff(expected.splitlines(), actual.splitlines())
        if row.startswith("+ ")
    ]


def main(baseline, candidate):
    pairs = [unexpected(baseline, candidate=False), unexpected(candidate, candidate=True)]
    for count, failures in pairs:
        if failures.keys() != EXPECTED.keys():
            raise ValueError(f"unexpected fixture set for {count} cases: {failures.keys()}")
    for name, code in sorted(EXPECTED.items()):
        (old_want, old_got), (new_want, new_got) = [
            failures[name] for _, failures in pairs
        ]
        if f"error[{code}]" not in old_got or f"error[{code}]" not in new_got:
            raise ValueError(f"{name}: diagnostic code changed")
        # Compare each complete diagnostic delta between revisions. The
        # standard-library location itself is already in both snapshots.
        old_delta = additions(old_want, old_got)
        new_delta = additions(new_want, new_got)
        old_removed = additions(old_got, old_want)
        new_removed = additions(new_got, new_want)
        if (old_delta, old_removed) != (new_delta, new_removed):
            raise ValueError(
                f"{name}: diagnostic delta changed\n"
                f"baseline {old_delta!r} {old_removed!r}\n"
                f"candidate {new_delta!r} {new_removed!r}"
            )
        source = "$RUST/core/src/panic.rs" if code == "E0080" else "$RUST/core/src/option.rs"
        detail = "$crate::panicking::panic_fmt" if code == "E0080" else "Some(#[stable"
        if source not in new_got or not any(detail in row for row in new_delta):
            raise ValueError(f"{name}: no added Rust source detail")
        print(f"{name} {code}: added source detail at {source}")
    print(f"Identical fixture drift in {pairs[0][0]} baseline and {pairs[1][0]} candidate cases")


if __name__ == "__main__":
    main(*sys.argv[1:])
