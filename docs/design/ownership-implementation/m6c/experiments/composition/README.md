# Can an owned translator, a frontend and a pass share one design?

[Decision log](../../decisions.md#combined-trial) · [Run the experiment](#reproduction) ·
[Ordinary frontend](src/frontend.rs) · [Incremental translator](src/translator.rs) ·
[Transformation](src/pass.rs) · [Typed fields and memory](memory.md)

**Yes for the cases below.** Each program has one authoritative graph.
The frontend and translator use the same Rust library. The pass reads
and changes the graph each built. A saved integer result keeps its
identity between calls. A scoped writer can call an ordinary helper.
The application chooses what it remembers.

```text
   ordinary owner                 owned translation job
         │                            │  next input
         │                            ▼
         │                     queue of block + map
         │                            │
         └───────┬────────────────────┘
                 ▼
     same writer and typed operands
                 │ append immediately
                 ▼
       draft with incoming edges
                 │ finish and verify
                 ▼
        read classified additions ───► plans
                 │                      │
                 ◄──────────────────────┘
                 │ check current operands and verify candidate
                 ▼
          updated module
```

This disposable workspace uses one `i64 -> i64` function per graph. Its
[typed records](src/ir.rs) are experimental. At finish and before each
edit becomes visible, [the checker](src/ir/output.rs#L39) prints LLVM IR
and sends it through the repository's real LLVMKit parser and verifier.
The parser's temporary copy is discarded. The pass works directly on
the original model's typed records. It never uses the printed text to
recover identity.

## What callers can do

The [frontend](src/frontend.rs#L27) implements `if x > 0 { x } else { x + 5 }`
with wrapping arithmetic. It writes the return block first, then
supplies that block's inputs as other blocks finish.

```rust
let mut b = entry.into_builder(&mut draft);
let Visit { mut block, state } = b.parts();
let x = *state.slot;
let c = block.positive(x);
b.cond_br(c, join.incoming((x,)), NewBlock::sealed())
```

The true path sends `x` to an existing destination. The false path
returns a fresh block containing the moved state. Its predecessor list
is closed. The body is open. The record owns a box, has no `Clone`
implementation and supplies no way to split itself. The scoped version
in the same file uses the same terminator. The ordinary entry uses one
guard macro. The scoped entry needs no caller macro.

The helper `add` runs under a short reborrow and can return a typed
operand to its enclosing block. A separately reopened visit can resolve
a saved ID for inspection. That ID alone cannot be passed to arithmetic.
Folding two literals returns a literal immediately. Symbolic additions
of zero are deliberately retained to give the pass work to do.

The [translator](src/translator.rs#L104) accepts a borrowed arithmetic
instruction per call. The input describes a toy program. The library
has no instruction decoder or application state layout.

```text
                     input x
                       │
                   x positive?
                  /           \
               yes             no
               y = x - 3       send x + 5 ─┐
               y positive?                 │
              /           \                │
          send y       send y + 5          │
              └────────────┴───────────────┘
                           ▼
                   return what arrived
```

For input 10 the answer is 7. For 2 the extra addition produces 4.
For -8 the last path supplies -3 directly. The join
parameter selects the sent value on whichever edge actually ran.
A PHI is LLVM's representation of this choice.

The job owns the draft and the queue. Each queue entry keeps its block
and application map together. Each branch can update its map using
ordinary getters and setters. The application uses `Rc::make_mut` for
a shared map and chooses the initial state for each child. Only the
branch into two new bodies requires [`Split`](src/build.rs#L17). A
mixed branch uses [`Carry`](src/build.rs#L11). Neither bound is needed
to open a builder, return a result or send an argument unconditionally.

## What an edit can invalidate

The [pass](src/pass.rs#L21) reads classified additions and returns
owned plans. Overlapping the borrowed observation with a mutable edit
is a compile error. Plans can outlive that observation.

```text
    Before                 After removing a        After reanalysis
    a = x + 0              a retired               a retired
    b = a + 0              b = x + 0               b retired
    use b                  use b                   use x
```

An old plan to replace `a` now reports `Retired`. The ID for `b` still
resolves. Its old plan to replace it with `a` reports `Changed` because
its left operand changed. A new inspection justifies replacing `b` with
`x`. [The edit](src/ir/analysis.rs#L97) checks the particular match on
which this transformation relies. This is sufficient for the modeled
rewrite. Other analyses can depend on additional facts.

## What went wrong inside the library

Keeping the builder and its state together was insufficient. An earlier
version let graph code pair the true edge with the false block and vice
versa. The resulting program was valid LLVM IR and computed the wrong
answer. A structural verifier cannot know which path the caller intended.

The [storage layer](src/package.rs) now distinguishes the roles of the
two routes. A [small constructor](src/ir/arms.rs) sees one fresh route,
creates its place and its directed edge together, and keeps the edge
constructor private. The [branch publisher](src/ir.rs#L229) cannot
exchange the arms or reconstruct them from labels. The application sees
the same branch syntax.

This is evidence for D13 at a specific boundary. Code inside the
constructor, the printer and the interpreter still needs review. The
fault control deliberately exposes the private constructor again.
Keep semantic comparisons alongside compile failures and IR verification.

## Reproduction

Use this directory on [8008d36e](https://github.com/r3bb1t/llvmkit/commit/8008d36e288e70133cd70b2884c7075f8e90c944)
with the accompanying experimental files. The [driver](check.py) runs
the program and compiles positive and negative variants in temporary
directories. It leaves the sources unchanged.

```sh
for v in 1.96.0 stable
do
    cargo +"$v" fmt -p composition -- --check
    cargo +"$v" clippy -p composition --locked --no-deps --all-targets -- -D warnings
    python3 check.py "$v"
done
```

| Check | Observed on Rust 1.96.0 and 1.101.0 |
| --- | --- |
| [Ordinary and scoped frontend](src/main.rs) | Identical printed IR before and after the pass |
| [Two live jobs of the same type](src/main.rs) | Start both, move them, resume independently and compare identical reports |
| [Inputs -32 through 32 and both i64 extremes](src/pass.rs) | For each build, 67 expected results matched before and after each of two rewrites |
| Draft completion | Empty seal and premature finish refused, caller retained the target or draft and continued |
| [Record fields](memory.md) | Identical printed IR for ordinary, scoped and both mixed orders before and after the store rewrite |
| Caller and internal misuse | 44 expected compiler rejections per toolchain, including a sibling transfer, wrong return type, leaked observation, forged plan, reversed arms, different field widths and nominal substitution |
| Callback syntax | Separate compiler refusal for passing the generic function item directly. The closure adapter compiled |
| Weaken the schema marker on the saved address ID | Three previously refused nominal substitutions compiled |
| Weaken the private edge constructor and reverse the labels | Verification accepted the program. The comparison with the source function failed |
| Drop the branch condition from the edit candidate | LLVMKit rejected an undefined value. The original printed IR, saved definition and results survived |

The result comparisons use a [small interpreter](src/ir/analysis.rs#L113)
over the records and separate Rust functions for the expected answers.
They do not execute the printed LLVM IR. The driver also checks that
the unmodified in-memory crates compile before relying on compiler
diagnostics. The stable toolchain reports existing warnings in LLVMKit
dependencies. Clippy is scoped to this package.

For the LSP observations run these with the workspace's rust-analyzer helper.

```sh
ra def src/frontend.rs 60 14
ra types src/frontend.rs 38
ra types src/translator.rs 129
ra types src/pass.rs 28
for f in src/*.rs src/ir/*.rs
do
    ra diag "$f"
done
```

Rust-analyzer resolved the branch to [the same method](src/build.rs#L167),
the frontend result to `Value<'_, i64, impl Site>`, the queued children
to `Pending<'f, Locals>` and the analysis collection to `Vec<Plan<'_>>`.
There is a diagnostics cost. When the application only supports moving,
asking for two fresh blocks with inferred arguments reports a mismatched
destination. Explicit argument types expose the missing trait bound.
The owned job constructor also needed an explicit `Owned::<App>`.

## Limits for the next discussion

* The model keeps its IDs inside a particular owner. Public job reports
  can leave it. Exported IDs shared across independently owned modules
  still need a separate instance policy.
* The conditional forms exercised here are two fresh blocks and an
  existing true destination with a fresh false continuation. Imported
  schemas, general memory access, backedges, switches, exceptions, arbitrary
  edits, imported instruction classification and persistent SSA remain
  separate work. The module model has one function.
* The constructor, common private storage lifetime, guard dependency,
  slot assignment and interruption paths have no general safety proof.
  The probe forbids unsafe code in its own crates. The guard dependency
  uses it internally. Application callbacks can abandon a draft.
* The pass copies the record vector and verifies the candidate before
  replacing the original. The renderer scans the records repeatedly.
  These choices make the trial easy to audit. No production cost,
  allocator guarantee, complete panic audit or M5 replacement follows.
