# What did completion cost in the probes?

From this directory at LLVMKit source `e9b0f0af` and trial models
`49ede698`, with the warnings-denied harness in this directory, run `python3 measure.py 1.96.0` and `python3 measure.py stable`.
The [launcher](measure.py) substitutes a [timed driver](measure.rs) for
each trial's main in temporary files. Rust 1.96.0 and 1.101.0, x86_64
Linux, shared AMD EPYC 9V74, opt-level 3. Each row uses 11 samples with
alternating order after a warmup. The script prints min, median and max.
Numbers below are medians from one run. A fresh run can differ markedly.

## Same repeated function, different construction style

Each batch creates and drops a store, gives it an ordinary fresh root,
builds the named functions with the same typed helper and returns the
store to a black box. The per-function alternatives are an explicit
fresh guard and a higher-ranked closure. The driver checks both lengths.
No formatting of output IR, parsing or verification is timed.

| Functions per batch | Direct µs, Rust 1.96 | Scoped µs, Rust 1.96 | Direct µs, Rust 1.101 | Scoped µs, Rust 1.101 |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 0.117 | 0.116 | 0.099 | 0.093 |
| 64 | 8.57 | 7.86 | 6.67 | 6.53 |
| 512 | 102.89 | 123.10 | 72.70 | 74.15 |

The observed ranges overlap. For 512 functions on Rust 1.96 the direct
range was 74–202 µs, scoped 89–201 µs. There is no convincing performance
reason here to prefer either interface. Neither model measures the cost
of a production use list, production name uniqueness or a custom folder.

## Reading readiness versus checking the incoming index

For completed graphs, compare another call to `next` with a separate
audit that walks all terminators, rebuilds a temporary incoming map,
sorts source occurrences and checks the stored vectors, destinations
and roots. Both paths see black-boxed inputs. Discovery, maintaining
the index, labels, parsing and graph allocation precede timing.

| Blocks | Ready ns, Rust 1.96 | Audit µs, Rust 1.96 | Ready ns, Rust 1.101 | Audit µs, Rust 1.101 |
| ---: | ---: | ---: | ---: | ---: |
| 5 | 2.93 | 0.376 | 8.77 | 0.940 |
| 19 | 2.64 | 2.08 | 5.16 | 2.96 |
| 131 | 3.11 | 23.49 | 3.29 | 29.18 |
| 1027 | 3.22 | 309.02 | 4.71 | 331.09 |

An already empty frontier is cheap to observe. A first call with queued
edges still performs work. The audit does substantially more, including
temporary allocation. **A deliberate internal deletion of one incoming
occurrence fools readiness in every row. The independent audit catches
it.** Keep that audit as an oracle. Its correctness benefit is real.
These numbers do not measure an LLVM verifier or justify removing one.
To compare production strategies later, include edge admission, memory
and mutation invalidation in the same end-to-end workload.
