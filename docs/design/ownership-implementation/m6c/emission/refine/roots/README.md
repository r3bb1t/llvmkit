# Root identity and independent construction

**[Recommended API and tradeoff](recommendation.md)** · [Downstream Rust](examples)
· [Checks and toolchains](#verification) · [Editor results](editor.md)

Base [b60fe720](https://github.com/r3bb1t/llvmkit/commit/b60fe720).
The emission experience, shared emitter, field paths, consuming
terminators, helpers and dynamic equality admission are approved.
Reopen only the source and visibility of construction identity.
No production changes or M7.

## Questions

- [x] Test whether an independent ordinary owner can give unchecked
  local evidence just by borrowing, pinning or checking an ID once.
- [x] Try an outer generative scope with ordinary construction inside.
- [x] Test fresh lexical binding once per root, including repeated sites.
- [x] Hide the context and compare temporary visit scopes with ordinary
  writers. Keep typed IDs in movable application state.
- [x] Locate the exact dynamic checks needed by independent owners.
- [x] Exercise nested and simultaneous libraries, abandonment, repeated
  visits, equality and nominal invariance. Run the earlier controls.
- [x] Compare the working caller surfaces and recommend a default.

## First counterexample

Run from here with a disposable output directory.

```sh
export TMPDIR="$(mktemp -d)"
for v in 1.96.0 stable; do
    rustc +"$v" --edition 2024 -Dwarnings independent.rs -o "$TMPDIR/independent"
    "$TMPDIR/independent"
done
```

[The weak program](independent.rs) deliberately accepts foreign live
operands. Both owners have a noncopyable session, distinct retained
allocation identities and a nominally invariant shape. The saved ID is
checked against the correct owner. A foreign ID is refused. Yet a value
returned by successful admission in one session can be passed to the
other session's local method. Rust can infer equal borrow lifetimes
for different places. This also compiles when both owners are pinned
and !Unpin. Pinning restricts relocation. It does not make a fresh
Rust type for each address.

The final case shows why even a correct batch check needs a boundary
that ties the issued operands to the consumer. Two successful admissions
do not establish that their results can be combined. There is no unsafe
Rust here. A runtime assertion compares the hidden owners to expose the
mistake that a slot-only implementation would miss.

Keep the [old counterexamples](../weak.rs), [returned alias](../../../validity/construction/loans.rs),
[previous holder experiment](../../../experiments/owner-loan-probe/README.md)
and [compiler controls](../controls). This is evidence against specific
encodings. It is not a universal impossibility proof.

## Scoped module

[Bind the owner outside the loop](outer.md). No public context
parameter is required. The lab uses the existing emission fixture with
its historical thread claim disabled. See [check.py](check.py) for
downstream compilation, feature checks and the LLVM oracle.

## Lexical binding

[One binding for many imperative calls](lexical.md) uses the same
view as the scoped form and requires no ambient state.

## Returning a session from a factory

[Movable ownership and short visits](visits.md) includes nonterminating
loans, error recovery, retained IDs and a consuming entry.

## Separate library and owner admission

[Compare external IDs, batched admission and live reborrows](boundary.md).
The separately compiled [peer](peer/src/lib.rs) requires no context
provided by the application.

## Editor and macro-free configuration

[Editor findings](editor.md) explain how the context parameter disappeared
from ordinary method completion. The check driver has an additional
`--no-macro` configuration that excludes the lexical guard dependency.

## Retaining established facts

[One width proof, fresh authorization on each visit](relation.md).
An immutable relation can travel with the actual two identities and
become local evidence again without another width comparison.

## Verification

Measured at [5c1eb851](https://github.com/r3bb1t/llvmkit/commit/5c1eb8513b32bf0b380bf6429f85e058ec6dcbb3).
The runners use the [pinned LLVM 22.1.4 oracle](../oracle.md). Run
from this directory with rustup, the named toolchains, rust-src,
rust-analyzer and Python 3. Set LLVM_AS and LLVM_OPT as described in
the oracle. Keep assertions enabled in Python. This is an isolated
research workspace.

```sh
set -e
export CARGO_TARGET_DIR="$(mktemp -d)"
for v in 1.96.0 stable; do
    python3 check.py "$v"
    python3 check.py "$v" --no-macro
    python3 guide.py "$v"
    (cd .. && python3 check.py "$v")
done
cargo +1.96.0 fmt -- --check
rustfmt +1.96.0 --edition 2024 --check controls/*.rs independent.rs
cargo +1.96.0 clippy --locked --no-deps --all-targets -- -D warnings
(cd .. && cargo +1.96.0 fmt -- --check)
(cd .. && cargo +1.96.0 clippy --locked --lib --no-default-features --features roots --no-deps -- -D warnings)
(cd .. && cargo +1.96.0 clippy --locked --all-targets --no-deps -- -D warnings)
python3 editor_probe.py
(cd .. && python3 editor_probe.py)
```

Results per toolchain were the same with rustc 1.96.0 and stable
1.101.0. These sets overlap. Do not sum their totals.

| Invocation above | Expected Rust rejections | LLVM modules assembled and verified |
| --- | ---: | ---: |
| `check.py`, lexical and scoped callers | 31 | 19 |
| `check.py --no-macro`, lexical dependency absent | 25 | 14 |
| `guide.py`, exact Rust snippets extracted from the recommendation | — | 3 |
| Parent `check.py`, earlier fixtures and production callers | 44 | 14 |

The main runner builds each positive control before requiring the
negative variants to fail with their specified diagnostic. It also
requires deliberately weak designs to compile and demonstrate the
mix-up. Cargo reports the experimental feature set and the macro-free
run checks the compiled artifacts. The parent fixture's default
`legacy-claim` preserves the previous comparison only. Neither new
configuration enables it. The earlier control sources are unchanged.
LLVM structural verification does not establish behavioral equivalence
or a universal safety proof.

rust-analyzer 1.96.0 returned 26 hover and completion results for
`python3 editor_probe.py` and 30 for the parent run. The server
logged file-watcher warnings without failing requests. Stable Cargo
warned about a redundant homepage on the existing llvmkit-ir manifest.
The lint and formatting checks above passed.

## Checkpoints

| Commit | Evidence |
| --- | --- |
| `633f2bed` | Pinned owner and successful dynamic-admission counterexample |
| `0feb3af5` | Explicit driver versus hidden module binding and invariant module brands |
| `bef23fe4` | Lexical module view with repeated and nested callers |
| `e5affff1` | Short visits, movable state, real early and late errors |
| `067dacb9` | Independent library, typed IDs and variance controls |
| `59975461` | LSP results and a configuration without the guard dependency |
| `03d28099` | Retained relation and fresh availability evidence |
| `5c1eb851` | Consolidated guidance and compiled reader examples |

The recommendation supersedes the earlier TLS choice only. Public
spelling and production changes are separate decisions. No work on
passes, arbitrary editing, the parser, general CFG design or M7 is
part of this trial.
