# What has to survive a visit?

[Compiling frontend](examples/frontend.rs) · [Counterexamples](controls/frontend.json)
· [LSP caller](editor_probe.py)

A source frontend lowers a polynomial in several steps. Each job owns its
open function and its local definitions. Moving the job and interleaving
another instance with the same Rust signature changes neither the saved
definitions nor their immutable relations.

```rust
let old = b.admit(locals.get(Total))?;
let (mut wide, x, y) = b.admit_pair(locals.get(Factors))?;
let product = recurrence(&mut wide, x, y, n);
let low = wide.low_word(product);
let next = recurrence(b, old, low, n);
locals.set(Total, b.id(next));
```

* Total selects an Id<i64>. Factors selects a WidthPair tying two saved
  definitions to one exact dynamic width. They are keys **relative to
  this source environment**, like field selectors. They neither identify
  IR objects nor promise availability. Ordinary direct fields work too.
* The parameterized lab spelling `Value<P, T>` requires a point and a
  shape. There is no omitted shape parameter. The helper's `T: Integer`
  binds an **exact** shape. The same loop runs on i64 and on admitted
  exact widths. A broad Runtime marker fails the bound. The truncation
  is explicit and legal for these zero-extensions. An equal width alone
  would not establish a legal truncation.
* The immutable width comparison happens in retain_pair. Reopening
  checks the supplied identities' home, including after interleaving
  independent owners. A fresh exact binder prevents substituting a
  different pair. The loop does not repeat those admissions. The
  example checks rejection of the other job's ID and pair. The same
  arithmetic also runs through the lexical and module-scope surfaces.
* Preserve runtime identity and the relationship together. A pair of
  independently replaceable IntDyn cells would lose equality. A mutable
  environment cannot lend that proof to a later generation of a slot.
  A source symbol may be rebound. An SSA identity keeps naming the
  original definition.

This reuses the [root lab](../emission/refine/roots/README.md) with
legacy-claim disabled. Its Rc tokens model distinctions only. Keep
production's D7 branded integer identities, not the lab's pointer
implementation. The example demonstrates moves without a writer lifetime.
It establishes neither Send nor availability in an arbitrary CFG.
Assertions and unwraps are research controls for fixed inputs.

## The real constraint on a generic collection

The compiler rejects the change `vec![total, factors]` (E0308) as well
as writing the scalar ID to Factors. A Rust Vec has one element type.
A return selected solely by a runtime name cannot have a Rust return
type selected by that name. An associated type works when the **key type**
selects it. When the name is dynamic, use a real domain classification,
visit the entry while its type is bound, or route the request through an
owner with an admitted schema. Splitting columns by exact type works
for known families. A typed integer index does not by itself distinguish
two tables, generations, or widths within IntDyn.

An open plugin that insists on persisting arbitrary future Rust payloads
in one homogeneous container and later retrieving them by untyped string
really does require some domain restriction, existential storage or
runtime interpretation. That is a counterexample to a blanket ban on
heterogeneity. Arbitrary unchecked retrieval cannot meet these requirements.
Keep plugin storage an application choice. An opaque equality key only
solves indexing, and cannot substitute for retained payloads.

## Editor and compiler

On d16a033b plus this lab, run `python3 editor_probe.py` with rust-analyzer
1.96.0 and `python3 check.py` with LLVM 22.1.4. Hover showed
`Vec<InstructionId<DynBrand>>`, `Occurrence<'_, DynBrand, Mutable>`,
`IntValueId<i32, DynBrand>`, `WidthPair` and
`Value<During<'_>, ExactWidth<'_>>`. Completion on lhs exposed role, user,
operand_key, resolved_key, definition, instruction_users and global_variable
along with standard conversions. The proposed endpoint getter was absent.
The native pull-diagnostic query with check-on-save disabled also stayed
empty for the deliberately bad unsaved erased_operand call. That is an
editor limitation. The rustc control independently reports E0599. Keep
family names in public hovers and test negative programs with rustc.

## Downstream check

At [Mergen 199805706ac0](https://github.com/NaC-L/Mergen/blob/199805706ac0/lifter/core/RegisterManager.hpp),
RegisterManagerBase::get and set use llvm::Value* for registers and flags.
[Includes.h](https://github.com/NaC-L/Mergen/blob/199805706ac0/lifter/core/Includes.h)
also declares opposite map shapes. Identifying a register from an
already known value needs just equality. Remembering the current
definition to compute with it later needs a typed payload. A reverse
map keyed by identity cannot replace forward state.

At [bin_lift 63be22cb](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6/crates/lift-llvmkit/src/builder.rs)
the backend chooses one Value and recovers an integer for cast operations.
A new source trait can project the result of a typed variable lookup,
keep predicates distinct from addresses and keep the emitter local.
The [frontend](examples/frontend.rs) demonstrates the distinction
without a CPU-specific API. Neither downstream project was modified.
