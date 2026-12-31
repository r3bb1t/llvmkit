# What survives the writer?

**A temporary writer identity alone would weaken D7.** A saved
`IntValueId<i64, Source>` still distinguishes the source from the
output after the last writer has gone away. The width alone cannot.
The [caller](main.rs) links the current llvmkit library and tests the
difference at an ordinary Rust map insertion.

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
shows why. `branded_once` additionally retires the brand permanently.
A writer-local lifetime supplies neither process-wide exclusion nor
permanent retirement.

## Reproduce

From the repository root with the production sources at
[0610b843](https://github.com/r3bb1t/llvmkit/commit/0610b843)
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
    rustfmt +"$v" --edition=2024 --check "$p/main.rs"
    python3 "$p/check.py" "$v"
done
cargo +1.96.0 test --locked -p llvmkit-ir \
    --test module_brands --test module_ownership --test position_folder \
    --test builder_typed_memory --test module_construction_drift -- --test-threads=1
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
