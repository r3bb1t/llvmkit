# How far does type safety reach inside emission?

The broad lab lets a private writer accept text and a result marker.
That was enough to evaluate inference. It would be an unsound basis
for the D13 architectural claim. In particular it could give a store
an integer result or present a load as a pointer. I tried moving
issuance behind a narrower module boundary.

[Operation implementation](lab/examples/record.rs) ·
[Only issuing module](lab/examples/typed/mod.rs) ·
[Failures at operation-layer visibility](controls/internal.rs)

```text
    load(Address)       add(Word, Word)       mul(Word, Word)
          └───────────────┬──────────────────────┘
                Expression<Word, Address>
                          │
                   fold or store ───► Word
                                     (no type supplied by writer)
    store(Word, Address) ────────────► ()
    ret(Word)            ────────────► Function borrowing rows + return
```

The tiny grammar uses a single pointer parameter and i64 words.
The trusted module stores typed operand roles in one row per emitted
instruction. The two source occurrences of `add(x,x)` remain distinct.
The result refers to the inserted row, or to the constant returned on
a fold. The return lives in its own slot. The completed view has a
reference to that occupied slot. Printing reads these records and never
decides how to complete the function. The only way a caller of
`emit` can specify a source is with an already available operand.
Even the operation implementation cannot mint a word from a slot.

Run `python3 run.py 1.96.0` and `python3 run.py stable` here with
the production dependency at `038fed9e`. The driver compiles the
bad programs at the same privacy level as the operation implementations.
Rust rejects a pointer in add, predicting a pointer from multiply,
predicting a result from store, reading a raw field, manufacturing a
word and importing an address from another open block. The positive
driver folds a constant sum without a row, loads, increments and stores.
It catches a deliberate application unwind **inside the writer loan**
after a complete multiplication. Reusing the earlier result for both
operands of a later add succeeds. The multiply remains visible. Reopening
after return fails. The external reader verifies the serialized body.

## Boundary of this result

This proves feasibility for the modeled roles. It does not prove the
meaning of a same-typed substitution. Replacing an add by a multiply
or swapping two inputs of a subtraction can still compile. Operation
and order need semantic fixtures. The issuing module is a trusted
boundary. The stored row number has no standalone liveness proof,
and no public constructor can turn a number back into an operand.

The model deliberately omits names, explicit reverse-use indexes,
separately registered constants, revisions and bookkeeping for compound
terminators. A single representable vector append or assignment is its
only graph change per emission. Neither a mid-commit fault nor a real
LLVMKit publisher is simulated. The existing
[publication evidence](../validity/construction/publication.md) still
governs the real signatures. Aligning the public examples with production
requires closing those gaps first. The typed experiment has no proposed
alternate public writer.
