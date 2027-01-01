# Which SSA definition did I keep?

Research starting at `d606d50c` on feature-71/m6-in-progress. The
[previous caller](../README.md) already distinguishes the uses repaired
by SSA from guesses that have no entry in the graph. The [state fork](../README.md#a-stale-state-can-still-publish-an-edge)
is the regression to beat. Production and M7 remain paused.

## Questions to test

* Does keeping just a variable or a block and variable identify the
  operand read before a later write? Can local arithmetic avoid exposing
  provisional identity? Compare keeping the actual instruction alive,
  a separate binding, and following simplification explicitly.
* Can an exclusive graph owner reject a late edge submitted from an
  otherwise valid snapshot after another visit closed the target?
* Does successful sealing settle identity, incoming values, both or
  neither when the inputs are cyclic? Exercise nested loops and revisit
  the same saved definition after several simplifications.
* Which checks are still necessary, and what can be settled once per
  origin, visit or edge? Compare execution as well as structural IR.

## Source boundaries

In [ssa_builder.rs](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
the owner of a variable declaration matters independently of the function.
`write_variable` updates the current binding. `read_variable_in` first
checks the admitted block, then uses that binding, creates a pending
PHI or chases predecessors. `try_remove_trivial_phi` can replace users,
retire an identity and revisit dependent PHIs recursively. `resolve`
follows a separate forwarding map and compresses the traversed path.
`Module::resolve` must continue to identify the original object only.
Use `python3 navigation.py` here with rust-analyzer 1.96.0. Compare with
[production admission](../navigation.py).

LLVM 22.1.4 [WeakTrackingVH](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/ValueHandle.h#L198-L209)
can follow replacement and is unsuitable as a mutable map key.
[SSAUpdater](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Transforms/Utils/SSAUpdater.cpp)
distinguishes availability at a position from the definition at block
end. The [PHI query](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Instructions.cpp#L200-L216)
reasons about materialized incoming values. None of these gives a
cloned construction session the right to add a predecessor. The Rust
research narrows forwarding to authorized SSA simplification.

## Retaining an earlier read

[Actual consumer](examples/receipt.rs) · [Graph owner](src/lib.rs) ·
[Write-once fallback](src/history.rs) · [Driver](cases.py) · [Provenance](UPSTREAM.md).

```text
entry (42) ──────────▶ prices (P) ─────▶ bill (Q)
   └── late (42 or 43) ───┘                 │
                                      save Q and Q+1
                                      write rate = argc
```

The same `rate` and `bill` identify two reads with different meanings.
The original operand is needed after the write. Keeping only the variable
or even the pair (block, variable) cannot recover it.

```rust
let price = b.read(rate)?;
let old = b.retain(price)?;
let plus_one = b.increment(price)?;
let charged = b.retain(plus_one)?;
b.set(rate, b.argument())?;
// After the queue moves and another writer visits the graph
let previous = b.resolve_ssa(old)?.value;
let current = b.read(rate)?;
```

The example keeps provisional LLVM IDs private. A local word passes
straight to arithmetic. Its exact earlier SSA meaning can be retained
explicitly. A private write-once variable in the original block makes
this possible with production APIs today. It never writes a hidden IR
instruction. The cost is another variable declaration and binding per
retention. The first experiment limits resumed use to the same open
block. A later use elsewhere needs its own availability evidence.

One non-cloneable owner encapsulates the actual module and its sole
`SsaState`. The latter's sealed set is authoritative inside this surface.
The consumer can copy its entire job. Both lexical and scoped loans
consult the same state on a new branch. After sealing bill a copied job
attempts a new branch there. It fails before changing the printed prefix.
The legal late branch to prices still succeeds. The test also rejects
a foreign variable and definition and checks the exact argument ID
through movement. This restricts the writer set by construction. The
raw production clone problem remains outside this surface.

Run from this directory on the commit introducing `examples/receipt.rs`.
Use Rust 1.96.0 and set LLVM_AS, LLVM_OPT, LLVM_USELISTORDER and LLVM_LLI
to matching LLVM 22.1.4 tools if needed. The Python drivers use a writable
executable temporary directory.

```sh
cargo +1.96.0 clippy --locked --all-targets -- -D warnings
python3 cases.py
cargo +1.96.0 run --locked --example receipt -- distinct
```

For argc 1 and 2, the receipt returns old price + (old price + 1) + argc.
Raw and O2 execution gave 86 and 87 with equal prices, 86 and 89 with
different prices. Both variants retire Q when bill is sealed. P can
still change after that event. Equal incoming prices later retire P as
well. In each visit the lab separately checks the original LLVM ID for
the expected live object or `ErasedValueId`. The retained addition stays
the exact same object even as its operand changes. An immutable result
identity guarantees neither an immutable operand list nor constant bits.

## Reusing the existing forwarding map

Run `python3 forward.py` from here using the same tools. The experiment
compares the unchanged receipt at `9b1326e6` with a disposable copy.
[The script](forward.py) adds a [query and diagnostic counter](probe.rs)
to the temporary SSA module and selects [an alternate adapter](direct.rs).
It keeps the actual production simplifier, graph and use registration.
Only explicit SSA resolution follows a link. The probe checks the session
and the actual endpoint. The adapter additionally restricts reentry to
the original point. The wide internal observation in the diagnostic
checks the current concrete i32 type. It is not a proposed public escape.

| `forward.py` on the receipt from 9b1326e6 | Initial | Bill sealed | Prices sealed | Repeat lookup |
|---|---:|---:|---:|---:|
| Original Q, late 42 | 0 | 1 | 2 | 1 |
| Original Q, late 43 | 0 | 1 | 1 | 1 |
| Registered addition, either case | 0 | 0 | 0 | 0 |

Counts are forwarding links before the actual lookup. The diagnostic
walk and its bound serve measurement only. Q initially denotes itself.
It then forwards to P. P forwards to 42 only in the equal case. Looking
up Q compresses the chain, so the next lookup traverses one link.
`SsaState::variable_count` fell from 3 to 1 because both private saved
bindings disappeared. IR was byte-identical in each pair and execution
matched before and after O2.

**Prefer the direct solution for optional retention.** Store an immutable
source key in the SSA handle. Never hash the changing winner. Reuse the
owner's simplification map. The experiment still carries an extra exact
ID for its assertion. That assertion and the write-once fallback are
experiment machinery. The existing map is also used by ordinary variable
lookup, so an absence of public retention would not on its own remove
the map. No claim about total allocations or lookup latency follows.
