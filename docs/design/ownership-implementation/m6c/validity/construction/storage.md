# Which identities must survive storage?

[Index](README.md) · [Earlier raw exchange](../availability.md) · [Independent jobs](../graph.md)

## Independent blocks

The [direct experiment](split.rs) borrows disjoint fields together.
They own distinct sequences and restrict emission to local effects.
The branch already fixes their roles. This is the actual calling pattern.

```rust
let (a, b) = (&mut pair.left, &mut pair.right);
a.add(10);
b.add(-10);
a.add(2);
b.add(-2);
let no = pair.right.ret();
let yes = pair.left.ret();
Module { left: yes, right: no }
```

The completed arms contain the instruction storage. No separate proof
tokens. The scoped form hides their assembly inside the branch operation.
A consumer writing independent bodies with ordinary loans must either
put the actual bodies back together or let an owner track their state.
A token protocol would recreate a problem that the owner can handle.
Prefer short separate visits when both operations need to mutate global
uses, names or metadata. A disjoint borrow of instruction lists confers
no authority to mutate those global resources concurrently.

The test rejects a reversal, a forgotten arm offered as a result, swaps
across two openings with the same role and combining their closed arms.
The raw vectors themselves **can** still move in the implementation. They
contain only i64 immediates and their order determines the program.
A structurally legal exchange can change program meaning. This is a
D13 limitation even when a verifier accepts the result. Use immutable
operand records, checked insertions and asymmetric semantic fixtures.
A private field alone proves little about code with access to it.

## What the compiler can protect inside a stored pair

In the earlier [import caller](../imported.rs) the representation owner
could exchange an i37 and i39 ID after checking types. The [new caller](sealed.rs)
imports real LLVMKit arguments from two modules. A single exact equality
check admits each pair. An opaque closure retains the records and lends
immutable members under a fresh invariant lifetime. The same helper
selects either value on later visits. A raw swap gets E0596. Cross-pair,
cross-owner and escaped member uses get E0521. Exported IDs retain the
integer category. Foreign resolution still fails.

The code that can construct a member from an arbitrary raw ID and marker
can **rebuild a lie**. The test successfully does that using a different
width. Moving the marker onto another struct would repeat the problem.
A narrower trial closes over both admitted IDs and accepts only the
selection. There is no member constructor in that operation. Rust refuses
to overwrite a raw field or substitute an unrelated closure. A whole
well-formed pair can still be exchanged for another. Preserve the owner
and operation identity alongside it where that matters.

This yields three design constraints.

* Bind owner identity at the graph root. The [initial transfer test](../roots.py)
  already rules out unrestricted restamping of sibling values. Keep
  application state inside the same opening when it needs live evidence.
  Ordinary exclusive owners can use distinct brands. Reusable exported
  IDs require owner admission before becoming live operands.
* Keep the smallest operation that **creates** evidence responsible for
  its actual operands. Consume the classified inputs there. When a helper
  needs only a choice, accept a choice and project from the original
  record. Do not offer an internal generic setter for classified fields.
* Arbitrary writes in trusted constructor code are outside what branding
  can rule out. Keep that code narrow and test the generated IR. Open
  issues include generalizing the restricted selector to mixed-width
  operations, retained public IDs across edits, and full D13 review of
  owner creation and the representation of each operand family.

## Reproduction and scope

At LLVMKit source `e9b0f0af` run `python3 trial.py split` and
`python3 trial.py sealed` here, then append `stable` to each command.
On Rust 1.96.0 and 1.101.0 the split trial rejects 4 programs. The
two positive paths produce byte-identical text, parsed and verified by
LLVMKit. The import trial rejects 6 programs and reproduces the internal
reconstruction gap. The captured pair occupies 32 bytes on this x86-64
host, measured with `size_of_val`. Its lifetime is independent of an IR
writer. The experiment holds the input module fixed. It makes no claim
that old evidence remains valid through an arbitrary edit.

The LLVM reference is [IRBuilder.h, conditional branching](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h)
and [the verifier's operand and block checks](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp).
These are D3, D4, D7 and D13 Rust controls outside the crate test suites.
Compare the [earlier application state costs](../availability.md#cost-at-the-application-boundary)
and [reversed branch control](../../experiments/composition/README.md).
