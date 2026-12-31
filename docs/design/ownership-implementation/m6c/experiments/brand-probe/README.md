# What survives the writer?

**A temporary writer identity alone would weaken D7.** A saved
`IntValueId<i64, Source>` still distinguishes the source from the
output after the last writer has gone away. The width alone cannot.
The [caller](main.rs) links the current llvmkit library and tests the
difference at an ordinary Rust map insertion.

For the single-input workflow, see [one identity for the whole build](#one-identity-for-the-whole-build).
For a constructor that owns unfinished work, see [the factory trial](factory.md).

```text
                  emit             after both writers end
source module  →  i64 result  →    source ID  ──✗    map of output IDs
output module  →  i64 result  →    output ID  ─────► map of output IDs
```

In the real named case, `table.insert(1, original)` fails with E0308
even after verification. In the shared `DynBrand` case, Rust accepts
`mixed.insert(1, x)` and the map contains the foreign ID. Subsequent
`b.resolve(mixed[&1])` returns `ForeignValueId`. The library protects
the graph, but application code can already read the wrong map entry.
Using `DynBrand` here models the loss of static distinction on saved
IDs. The caller does not modify production storage.

## What the alternatives buy

| Persistent evidence | Different source and output types | Separate modules with the same label | Storage consequence |
| --- | --- | --- | --- |
| Current registered brand | Rust rejects the mix | Another live claim fails. Reusing the brand after drop still requires a generation check | Named IDs can be `'static` |
| Shared `DynBrand` | Both use the same type | Checked on resolution | Jobs fit one collection |
| Trial reusable label | Rust rejects the mix | Both jobs can exist. Checked on resolution | Same-label jobs fit one collection and the IDs can be `'static` |
| Trial fresh identity for the whole module | Rust rejects the mix even across writer visits | Separate identities cannot be interchanged | A single plain `Vec` cannot hold the differently branded owners. The identity is bounded by the guard or callback |

The [trial](main.rs) wraps real `Module<DynBrand>` and
`IntValueId<i64, DynBrand>` values in private, invariant types. The
caller writes a typed function, combines ordinary and protected
emission, returns a saved ID and reads it after another visit. The
ordinary local example consumes a guard supplied by the caller.
The scoped example introduces a fresh identity through a higher-ranked
callback. They share `across_visits`. No worker context is involved.
The existing [guard experiment](../owner-loan-probe/README.md) records
the dependency's reliance on unsafe operations internally.

These are external experiments. The inner library still performs its
normal checks and does not see the trial labels. This demonstrates
type separation at the caller boundary. It does not establish an
internal representation satisfying [D13](../../decisions.md#internal-acceptance-test),
remove the production registry or prove availability in another block.
The choice of public names remains open.

## Why a reusable label cannot stand in for uniqueness

The [module registry](../../../../../../crates/llvmkit-ir/src/module.rs#L2278-L2318)
establishes at most one live owner per registered brand. A
[`UniqueBrand` caller](../../../../../../crates/llvmkit-ir/src/value.rs#L536-L555)
can reuse a live value's slot under the destination's access rights
without comparing the modules. [Typed field lowering](../../../../../../crates/llvmkit-ir/src/struct_schema.rs#L684-L694)
uses this property. If several modules share a label, equal slot
numbers can refer to unrelated definitions. Such a helper must receive
independent proof of identity or check the owner before using the slot.

Even a registered brand can be reissued after drop. The
[integer resolver](../../../../../../crates/llvmkit-ir/src/value_id.rs#L1032-L1041)
checks the instance tag and liveness. The
[stale-ID test](../../../../../../crates/llvmkit-ir/tests/module_ownership.rs#L399-L416)
shows why. `branded_once` additionally retires the registry entry permanently.
A writer-local lifetime supplies neither process-wide exclusion nor
permanent retirement.

## Unique by default and reusable by choice

**Option C, under review.** Keep a permanent type on each saved ID.
Choose whether its type names a unique live module or a family of
independent modules at construction. The name string is just text.
The [client](jobs.rs) uses these [experimental constructors](modes.rs)
without a caller macro.

```rust
let source = Module::<Lifted>::new("input")?;  // Module<Lifted>
let output = Module::<Final>::new("output")?;  // Module<Final>
let a = Module::<Lifted>::reusable("a")?;      // Module<Reusable<Lifted>>
let b = Module::<Lifted>::reusable("b")?;      // Module<Reusable<Lifted>>
```

```text
what gets saved                     where it can go
Lifted result ────────────────────✗  map of Final results      Rust rejects
Lifted result ────────────────────✗  map of Reusable<Lifted>   Rust rejects
a result ───► b's plain map ──────✗  b.resolve(...)            ForeignValueId
a result ───► a's own map ────────►  a.resolve(...)            live result
```

The registered constructor can report `InUse` even on a single thread.
An independent invocation could still hold the same process-wide
claim. Never silently fall back to reusable storage. A library helper
can take `&mut Job<B>` and let the caller choose. Reserve `UniqueBrand`
for code that depends on uniqueness. A second registered generation
after drop still rejects an earlier generation's saved ID.

The same generic client starts a function with ordinary emission,
saves a block and its typed result in an owned map, then borrows the
module again. A scoped writer adds the saved result to itself and
returns it. The job satisfies `'static` between visits. Reopening the
block after `ret` fails with `PositionAfterTerminator`. The ID resolves
in its owner, yet the next function's entry rejects it with
`OperandUnavailable`. These checks answer different questions.
The trial uses today's fallible builder operations. It tests ownership
and does not establish infallible arithmetic.

### Why distinguish a job from a block?

[Mergen creates a lifter](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterStages.hpp#L14-L24)
whose [constructor creates its own module and builder](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass.hpp#L1346-L1358).
Instances can share the spelling `lifter_module`. A
[snapshot](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L156-L164)
holds register and flag results, memory state and a source block.
The [worklist restores state by block](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LiftDriver.hpp#L7-L24).
The [optimizer takes the function's parent module](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/MergenPB.hpp#L39-L58).

Discovering another path needs more application state within the job.
Separate, independently owned inputs are a reason to choose reusable
modules, even in a sequential program. Mergen's pipeline illustrates
the first case. It does not settle whether a caller wants several
input modules alive. A compiler can make the same choice for translation
units. The application defines the roles and the state it saves.

### Where the distinction can disappear

Run [the commands below](#reproduce) against production sources at
`b268703f`. The driver exercises these boundaries.

* **Constructor overlap in the current library.** [The caller](main.rs)
  registers `DynBrand` using [`branded_once`](../../../../../../crates/llvmkit-ir/src/module.rs#L6554-L6591).
  Another registered claim fails while live and again after retirement.
  [`dynamic`](../../../../../../crates/llvmkit-ir/src/module.rs#L6641-L6651)
  can still create `Module<DynBrand>` during and after that claim. The
  old ID is refused. This limits the documented retirement guarantee.
  `DynBrand` has no `UniqueBrand` proof. In C, put the unique bound on
  registered constructors including permanent retirement. Rust rejects
  attempts with `DynBrand` or `Reusable<Lifted>` in the trial.
* **D13, running example.** [The adapter](modes.rs) wraps actual
  `DynBrand` storage for reusable modules. A helper taking the wrong
  label fails inside the adapter. When the [driver](check.py) edits
  that helper in memory to extract the raw fields, Rust accepts the
  mix and only the instance check rejects it. This representation
  fails the internal design goal.
* **D13, compile-only comparison.** [The typed helper](typed.rs)
  retains `Reusable<L>` inside the real `Module`, `BlockId` and
  `IntValueId` types. Rust rejects an unrelated `Reusable<R>` at
  [resolution](../../../../../../crates/llvmkit-ir/src/module.rs#L6807),
  [block positioning](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L1394)
  and [operand admission](../../../../../../crates/llvmkit-ir/src/ir_builder/position.rs#L802).
  Keep that type through the implementation. Creating multiple
  owners with that exact storage type and auditing the lowest-level
  slot operations remain open. The comparison never constructs them.

## One identity for the whole build

**New trial for review.** Give the construction a fresh identity. Let
successive block writers use it. Keep the application role, such as
`Lifted` or `Final`, in the finished module and any exported IDs.

```text
                  lift an input
       ┌─────────────────────────────────────┐
       │ borrow block → x = add(arg, arg)   │
       │ release it   → keep x in a map     │
       │ borrow again → y = add(x, x)       │
       │ scoped visit → z = add(x, y)       │
       └───────────────┬─────────────────────┘
                       ↓
             owned module + saved ID
                       ↓
              analyze → build Final
```

[Mergen restores state across block visits](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LiftDriver.hpp#L7-L24).
[bin_lift takes a temporary mutable builder](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs#L69-L100).
For this pattern the application can keep its own map of typed
results through the whole construction. The temporary writer borrow
ends after each visit. A new path still needs its own availability
proof. The [model](scope.rs) deliberately covers just one append-only
block with an i64 parameter.

### Entry choices

The [client](visits.rs) calls a named Rust function at the outer
boundary. Its body owns the module builder and passes ordinary mutable
references to helpers. The closure form lends the same block interface.

```rust
fn lift() -> Job<Lifted> {
    ModuleBuilder::scope(emit)
}

let a = lift();
let b = lift(); // a remains alive
```

The callback must accept a builder for any fresh lifetime. The builder
and its integers carry that lifetime invariantly. The library lends
each construction a distinct identity without a registry, a thread
claim or a caller macro. The function item still crosses a callback
boundary. The standard-library-only run exercises this route.

For a caller that wants to write statements directly at the outermost
level, the other run uses [generativity](https://docs.rs/generativity/1.2.1/).

```rust
make_guard!(key);
let mut m = ModuleBuilder::<Lifted>::new(key.into());
let x = m.entry().arg();
let y = twice(&mut m.entry(), x);
let done = m.finish(y);
```

The guard is consumed once for the construction. This option inherits
the dependency's internal unsafe code and reliance on drop timing.
Neither route needs a new identity for each arithmetic operation.
The [registered option](#unique-by-default-and-reusable-by-choice)
can avoid both the outer callback and the guard, at the price of
refusing an overlapping claim.

### Returning unfinished work

The [separate caller](handoff.rs) imports the experiment as `kit`.
The trial declaration macro supplies a fresh guard in the caller's
scope. The caller has no direct dependency on `generativity`.

```rust
module_builder!(builder: Lifted);
let mut work = start(builder);
step(&mut work);
step(&mut work);
let module = finish(work);
```

```text
caller creates identity
    └── start → work → step → step → finish → owned module
                └── typed map ───────┘
```

`Work<'id>` owns a builder and a typed map. Its lifetime tracks the
construction across calls. A block writer borrows it for just one
visit. The scoped form calls `ModuleBuilder::scope(run)` with the same
function used by the direct caller. The trial keeps completed results
from repeated calls to the same macro site alive together. The
[current module_new!](../../../../../../crates/llvmkit-ir/src/module.rs#L2466-L2506)
claims a registered brand per expansion site and can refuse that case.

Run [the commands below](#reproduce) against `bed67fc2`. Swapping the
builders or putting one build's integer in the other map produced
E0716. Consuming the builder twice produced E0382. A helper creating
its own guard and trying to return unfinished work produced E0515.
An expression that hid the declaration in an inner block also failed
with E0716. This explains the declaration syntax in the trial. A
factory that must return unfinished work independently of the caller's
scope can use the separate [owned job experiment](factory.md).

### What the compiler established

Run [the commands below](#reproduce) with the production crate at
`6f63bf56`. The [driver](check.py) compiles the library and client
separately, then changes individual uses in memory.

| Attempt | Outcome |
| --- | --- |
| Reuse an integer from the earlier loan of this block | Accepted through ordinary and scoped calls |
| Insert the other construction's integer into the local map, add it, save it or finish with it | Rejected even when both roles are `Lifted` |
| Push a foreign typed pair directly into the active storage | Rejected |
| Reconstruct an integer from its raw slot inside the ordinary builder | Rejected by the storage module's privacy boundary |
| Keep a local integer as `'static` | Rejected |
| Return an owned module and an explicitly saved ID | Accepted. A different role fails to type-check. A different instance of the same role returns `None` on lookup |

**Counterexample.** Replace the fresh key with a constructor that lets
the caller choose an invariant lifetime. Rust can then identify the
lifetimes of independent builders. A computes 7 + 7 in slot 1 and B
computes 3 + 3 in its own slot 1. B accepts A's result as an operand
and silently reads B's slot twice, yielding 12. The correct outcome
is rejection before emission. This is a deliberately weakened model.

**Limits.** The active model stores typed pairs and the arithmetic
path performs no owner comparison. A helper inserted inside the
storage module can still rebuild an integer from a raw slot. Finishing
converts the pairs to indices. The trial uses `Rc` identity for exported
IDs, so they lack the production ID's `Copy` property. It models neither
general control flow nor editing, erasure or verification. Collapsing
return and completion into `finish` is local to this experiment.

The current [`ModuleBrand`](../../../../../../crates/llvmkit-ir/src/module.rs#L2260)
requires `'static`. The driver confirms E0478 for a borrowed brand.
An active identity would need to coexist with the durable role or the
representation would have to change. Keep the proof required by
[field lowering](../../../../../../crates/llvmkit-ir/src/struct_schema.rs#L684-L694)
until a replacement proves the same fact. D13 remains open inside
storage.

## Reproduce

From the repository root with the production sources at
[bec7b9a9](https://github.com/r3bb1t/llvmkit/commit/bec7b9a9)
and this experiment present, run the following. The stable toolchain
in the recorded run was Rust 1.101.0. The Python driver uses Cargo's
locked workspace and the sibling guard experiment's locked dependency.
Run the toolchains sequentially when sharing a target directory.
Concurrent builds can overwrite the top-level library between calls
to rustc, producing E0514.

```sh
set -e
p=docs/design/ownership-implementation/m6c/experiments/brand-probe
for v in 1.96.0 stable
do
    rustfmt +"$v" --edition=2024 --check "$p/"*.rs
    python3 "$p/check.py" "$v"
done
cargo +1.96.0 test --locked -p llvmkit-ir \
    --test module_brands --test module_ownership --test position_folder \
    --test builder_typed_memory --test module_construction_drift \
    --test ownership_boundaries -- --test-threads=1
```

The [driver](check.py) runs the valid caller with warnings denied,
checks the diagnostic categories of existing D7 and position fixtures,
then changes individual uses in memory. The role and registered map
mixes failed with E0308. Rust reported E0716 at the guard for local
identity mixing and the `'static` attempt. The nested callback mix
failed with E0521. The selected production tests passed. The driver
checks the error category. Diagnostic wording and soundness require
separate review.

## Reference points

* [bin_lift's session](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs#L69-L100)
  borrows a backend on each step. [Mergen's register state](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L73-L74)
  holds results in application storage. Neither requires application
  state to become part of llvmkit.
* [LLVM's verifier](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L5629-L5646)
  checks cross-module uses of functions and globals in the IR. It
  cannot validate a caller's Rust map.
* [SlotMap](https://docs.rs/slotmap/latest/slotmap/macro.new_key_type.html)
  uses different key types to separate maps. A shared key type by
  itself cannot distinguish instances. [Generativity](https://docs.rs/generativity/1.2.1/generativity/)
  supplies fresh local identities with a different storage tradeoff.
