"""Verify paired IR and measure standalone Rust release workloads on one CPU."""

import argparse
import csv
import hashlib
from pathlib import Path
import random
import re
import statistics
import subprocess


WORKLOADS = (
    ("lifting", "lifting", 1800),
    ("arithmetic", "arithmetic", 90),
    ("arithmetic", "scoped", 90),
    ("instrument", "instrument", 350),
    ("instrument", "scoped-instrument", 350),
    ("clone-loop", "clone-loop", 500),
    ("spill-invoke", "spill-invoke", 450),
    ("warm", "warm", 2200),
)


def invoke(*argv, **kwargs):
    return subprocess.run(argv, check=True, capture_output=True, **kwargs)


def verify(directory, label, content, llvm):
    path = directory / (label + ".ll")
    path.write_bytes(content)
    bitcode = path.with_suffix(".bc")
    invoke(llvm / "llvm-as-22", "-preserve-bc-uselistorder", path, "-o", bitcode)
    invoke(llvm / "opt-22", "-passes=verify", "-disable-output", bitcode)
    invoke(llvm / "verify-uselistorder-22", path)
    roundtrip = invoke(llvm / "llvm-dis-22", "-preserve-ll-uselistorder", bitcode, "-o", "-")
    return roundtrip.stdout.split(b"\n", 1)[1]


def compare_fold(directory, base, head, llvm):
    left = invoke(base, "fold", "1", "ir").stdout
    right = invoke(head, "fold", "1", "ir").stdout
    assert left == right
    canonical = verify(directory, "fold-native", right, llvm)
    assert b"%sum = add i32 %0, 3" in canonical
    assert b"%equal = icmp eq i32 %sum, 0" in canonical
    assert b"%sum1" not in canonical
    original = right.replace(
        b"  %sum = add i32 %0, 3",
        b"  %before = add i32 1, 2\n  %sum = add i32 %0, %before",
    )
    assert original != right
    cmd = (llvm / "opt-22", "-passes=instsimplify,verify", "-S", "-o", "-")
    assert invoke(*cmd, input=original).stdout == invoke(*cmd, input=right).stdout


def rss_and_allocations(binary, workload, repeats, cpu, time):
    process = invoke(
        time, "-f", "peak_kib=%M", "taskset", "-c", cpu, "env",
        "LD_PRELOAD=libmemusage.so", binary, workload, str(repeats),
    )
    trace = re.sub(r"\x1b\[[0-9;]*m", "", process.stderr.decode())
    allocations = sum(
        int(match.group(1))
        for match in re.finditer(r"^\s*(?:malloc|calloc|realloc)\|\s*(\d+)", trace, re.M)
    )
    heap = re.search(r"heap peak: (\d+)", trace)
    rss = re.search(r"peak_kib=(\d+)", trace)
    if not allocations or not heap or not rss:
        raise ValueError(trace)
    return allocations, int(heap.group(1)), int(rss.group(1))


def percentile(values, fraction):
    return statistics.quantiles(values, n=100, method="inclusive")[round(100 * fraction) - 1]


def summarize(samples, rng):
    base, head = zip(*samples)
    ratios = [right / left for left, right in samples]
    estimates = [
        statistics.median(rng.choices(ratios, k=len(ratios))) for _ in range(10_000)
    ]
    return (
        statistics.median(base) / 1e6,
        statistics.median(head) / 1e6,
        percentile(base, .05) / 1e6,
        percentile(base, .95) / 1e6,
        percentile(head, .05) / 1e6,
        percentile(head, .95) / 1e6,
        statistics.median(ratios),
        percentile(estimates, .95),
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("base", "head", "llvm", "out"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--cpu", required=True)
    parser.add_argument("--time", type=Path, default=Path("/usr/bin/time"))
    parser.add_argument("--pairs", type=int, default=24)
    parser.add_argument("--case", action="append", choices=[row[1] for row in WORKLOADS])
    args = parser.parse_args()
    if args.pairs < 20:
        parser.error("at least 20 paired runs are required")
    args.out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(73)
    version = invoke(args.llvm / "opt-22", "--version").stdout.decode()
    if "LLVM version 22.1.4\n" not in version:
        raise ValueError(version)
    with (args.out / "pairs.csv").open("w") as stream:
        writer = csv.writer(stream)
        writer.writerow(("workload", "pair", "first", "base_ns", "head_ns"))
        for base_case, head_case, repeats in WORKLOADS:
            if args.case and head_case not in args.case:
                continue
            left = invoke(args.base, base_case, "1", "ir").stdout
            right = invoke(args.head, head_case, "1", "ir").stdout
            assert left == right, head_case
            canonical = verify(args.out, head_case, right, args.llvm)
            print(head_case, "verified", hashlib.sha256(right).hexdigest(),
                  hashlib.sha256(canonical).hexdigest(), flush=True)
            samples = []
            for index in range(args.pairs):
                programs = [(args.base, base_case), (args.head, head_case)]
                first = index % 2
                if first:
                    programs.reverse()
                times = [
                    int(invoke("taskset", "-c", args.cpu, program, scenario, str(repeats)).stdout)
                    for program, scenario in programs
                ]
                if first:
                    times.reverse()
                samples.append(tuple(times))
                writer.writerow((head_case, index + 1, "head" if first else "base", *times))
                stream.flush()
            print(head_case, "base/head ms, base p5/p95, head p5/p95, ratio, upper",
                  " ".join(f"{value:.4f}" for value in summarize(samples, rng)),
                  flush=True)
            print(head_case, "allocation calls/peak heap bytes/peak RSS KiB",
                  rss_and_allocations(args.base, base_case, repeats, args.cpu, args.time),
                  rss_and_allocations(args.head, head_case, repeats, args.cpu, args.time),
                  flush=True)

    if not args.case:
        compare_fold(args.out, args.base, args.head, args.llvm)


if __name__ == "__main__":
    main()
