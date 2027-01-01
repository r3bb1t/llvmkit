# Panic freedom before consolidation

**Investigation baseline** [23ae5804](../publication/README.md).
This investigation led to [mandatory D18](../architecture.md#d18-panic-freedom-across-safe-calls).
Use the [consolidated gates](../architecture.md#ci-acceptance-gates) for
implementation review. The evidence below predates adoption and changes
no production behavior.

## Start here

[D18 history](../doctrine-drafts.md#d18-panic-freedom-across-safe-calls)
· [Acceptance criteria](acceptance.md)
· [Failure boundaries](boundary.md)
· [Open defects](../production-findings.md)

The four original sites have no demonstrated safe trigger under the
recorded invariants. The original filter missed other edges. The closed
write removes the relevant operations, including the rollback path.
In contrast, two production APIs panic on safe inputs before allocation.
An optimized leaf is feasible. A production guarantee is still open.

## Reproduce from this directory

Use x86_64-unknown-linux-gnu, Rust 1.96.0 with rust-src, Clippy, rustfmt
and rust-analyzer, Python 3.12 and LLVM 22.1.4. Set `LLVM_AS`,
`LLVM_OPT`, `LLVM_USELISTORDER` and `LLVM_LLI` to the corresponding
tools, including verify-uselistorder. Use a fresh Cargo target and an
executable temporary directory with space for all three builds. Keep
the default unwind strategy and leave Python assertions enabled.

```sh
export PYTHONDONTWRITEBYTECODE=1
python3 navigation.py
python3 origins.py
python3 gate.py
python3 trial.py
python3 capacity.py
python3 integrated.py
python3 lint.py --workspace
rustfmt +1.96.0 --edition 2024 --check *.rs
```

The successful run includes **expected failures** in child processes
and compiler controls. Treat stale failure expectations as failures of
the replay. Runs use the checked-in research and root lockfiles for
different tasks. The opt-1 configuration changes optimization in the
isolated research manifest. It does not activate the whole workspace.

| Checkpoint | Evidence |
|---|---|
| 4661fdc0 | Pause and scope |
| 5b3abf99 | Four origins and LSP production trace |
| 9d99ba7b | Exception reconciliation and external LLVMKit replay |
| 7de022da | Closed write, rejected links, execution and cost controls |
| edc45e09 | PF-1 and PF-2 production reproducers and shape alternative |
| cb61c05c | Transitive checks, Clippy inventory and negative controls |
| d1092a79 | Checked opt 1, expanded LSP and bounded mutation tests |

## Investigation gates

1. Reconcile production behavior, AGENTS.md, published D1–D11 and the
   [drafts](../doctrine-drafts.md) using source, history, compiler and LSP.
2. Resolve the four optimized publisher references to their actual
   origins, failure predicates and reachability assumptions. Include
   cleanup and transitive paths.
3. Experiment with a closed issuer and structurally simpler storage.
   Compare checked debug and optimized code. Preserve direct emission,
   immediate effects, multiplicity, folding, scoped and ordinary loans.
4. Exercise complete real LLVMKit paths and independent LLVM execution
   in both profiles. Add positive and negative enforcement controls.
5. Propose a reviewable panic contract and acceptance gates. A passing
   example, lint or optimized build alone is insufficient.

Do not count allocation policy, consumer failures, malformed IR, compiler
diagnostics and library panics as a single failure mode. Record what
was actually demonstrated, including failed controls.

## Production navigation and four origins

Run `python3 navigation.py` from this directory with rust-analyzer
1.96.0 and the workspace dependencies available. All fifteen stdio requests
completed on the baseline, despite workspace watcher and cyclic
development-dependency warnings. The two `resolve` methods had 99
(module view) and 3,203 (owner) references. The corresponding
`try_view` counts were 13 and 22. These include tests. The checked
definition led to value_id.rs, with 45 `ViewIn` implementations and
12 references to the local live-data gate. Registration led to
instruction.rs and reverse-list insertion to use_list.rs. The dynamic
constructor's hover showed a real `ModuleIdExhausted` error.
Each mask constructor had three references in lib.rs and
vector_utils_parity.rs. Definition navigation from allocation and
the dynamic write went to Vec's mod.rs and cell.rs respectively.
All 82 reported intrinsic ID helper references were in intrinsics.rs.

Run `python3 origins.py` for the [exact trace](origins.md).
[Provenance](UPSTREAM.md). The four direct references reproduced
with and without line tables. None is evidence of a demonstrated
client-triggerable panic. Transitive and debug obligations remain.

## Current contracts and real construction

[Reconciliation and outcomes](contracts.md). Run `python3 integrated.py`
here with Rust 1.96.0, Python 3.12, an executable temporary directory,
Cargo dependencies for ../functions and the LLVM 22.1.4 tool paths
described in the [publication setup](../publication/README.md).
Use a separate CARGO_TARGET_DIR for these profiles. Keep Python
assertions enabled. Select `debug`, `release` or `workspace` individually to restrict
the replay. The last uses the workspace's optimization level of 1.

## Closed publication prototype

Run `python3 trial.py` in the same environment. See the [design,
measurements and limitations](design.md). The real library and this
experiment are different artifacts. The latter is a feasibility test.

## Open production findings

Run `python3 capacity.py` for [PF-1 and PF-2](capacity.md).
Both mask helpers panic on safe inputs before allocation. The independent
alternative checks only the lane and materialization boundaries.

## Enforcement and transitive paths

Run `python3 lint.py --workspace`, `python3 origins.py` and
`VERBOSE=1 python3 gate.py`. Use the pinned Clippy, rust-src and
LLVM_OPT. [Results and residuals](enforcement.md) include source
counts, child processes, negative mutations and transitive paths.

## Failure ownership and bounded checks

See [failure boundaries and the transitive checklist](boundary.md).
The [finite construction replay](design.md#bounded-enumeration-on-the-actual-writer)
is part of `trial.py`. The real integrated examples also passed the
checked opt-1 configuration.
