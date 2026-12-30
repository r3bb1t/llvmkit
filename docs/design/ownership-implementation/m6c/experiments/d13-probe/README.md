# Preserving availability inside a builder

A Rust experiment for the [M6C design](../../README.md#application-state-across-builder-loans)
at [5a617e81](https://github.com/r3bb1t/llvmkit/commit/5a617e81de784f5ace3af6116f3a688bb393c090).
The isolated crates use an append-only event trace. No llvmkit API or production
dependency changes here. Names are provisional.

## Read the comparison

The [ordinary consumer](src/main.rs) owns a worklist. Its
[adapter](src/lib.rs) supplies the nested structure, field types and host data.
The [library](graph/src/retained.rs) knows only typed operands and pairs.
An ordinary visit and a scoped visit share the same update helper. A successful
write takes effect immediately, including when a later operation fails.

```text
        good                         invalid
    [left  | x]                  [left  | input]
    [right | input]              [right | x]       x exists only on the left
```

With fixed path types an enum can represent the worklist entirely in caller
code. The recursive trait object attempt in [check.py](check.py) still
instantiates longer path types at each split. A separately stored ID and
block can be mismatched before use. The fallback graph check rejects that
case. The primary model instead hides the path type while keeping the
block and its available operands together.

### Borrowed access

Only [storage.rs](graph/src/retained/storage.rs) can address the fields of
`BoundBlock`. Its constructors require operands valid at the current point
or the permanent parent of a fresh successor. The queue item has a
nameable Rust type. A method lends the writer and matching operands
together. The exclusive function borrow and invariant marker work together.
The scoped entry point calls that ordinary method. Termination consumes
the block.

[internal.py](internal.py) compiles deliberate mutations in temporary copies.
The normal builder module fails to swap just the stored operands. Moving
the injection into the storage module makes it compile. In that case the
add accepts the wrong value and an independent check reports
`Err(Unavailable)`. This is a counterexample to treating privacy as a
proof inside the representation itself. The test deliberately inserts
incorrect code. The external caller has no such operation.

### Consuming access

The [alternative](graph/examples/opaque.rs) captures the inputs in an
anonymous closure. `use<'f>` keeps the function identity while excluding
the previous writer lifetime from the opaque type. The caller can invoke
the item and work with ordinary references or use the scoped helper.
The caller must package the item again for a later visit. There is no
`Box` or per-item heap allocation for the closure itself. This experiment
uses a fixed field layout and inferred queue type.

Rust rejects direct access to the stored captures even from the defining
module. The exclusive loan rejects exchanging live fields. Code able to
write a raw index can still manufacture invalid data. The deliberately
corrupt example compiles and fails the independent post-construction
audit. That audit is an experimental oracle and provides no construction
authority. The type behind a stored closure also needs care in a public
API that callers want to name.

See the Rust documentation on [swap](https://doc.rust-lang.org/stable/std/mem/fn.swap.html),
[privacy](https://doc.rust-lang.org/reference/visibility-and-privacy.html),
[closure captures](https://doc.rust-lang.org/reference/types/closure.html)
and [precise lifetime capture](https://doc.rust-lang.org/edition-guide/rust-2024/rpit-lifetime-capture.html).

## Reproduce

From this directory use Python 3, rustup and the locked Cargo dependency.
The [output](results/check.txt) was captured against the base above with
these commands on x86-64 Linux. The recorded stable compiler identifies
itself in the log. Substitute its version for `stable` when needed.

```sh
for version in stable 1.96.0; do
    python3 check.py "$version"
    python3 internal.py "$version"
done
cargo +stable run --locked --quiet -- 0 > good.ll
llvm-as good.ll -o /dev/null
llvm-as results/wrong-branch.ll -o /dev/null
llvm-as results/wrong-result.ll -o /dev/null
```

The optional assembly checks require LLVM. Only the sibling use should
fail verification. [The original](results/good.ll) comes from the
[renderer](src/render.rs). In [wrong-branch.ll](results/wrong-branch.ll)
the right branch uses the left result. In [wrong-result.ll](results/wrong-result.ll)
the left arm returns the old input. LLVM accepts the latter even though
the consumer wanted an updated value. The log used the LLVM 22.1.2
verifier via its C API outside the Rust experiment. Source review used
[LLVM 22.1.4](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L5164-L5186).
These are Rust representation and trace controls specific to the design.
The closest upstream fixture is [dominates.ll](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/test/Verifier/dominates.ll).

## Limits

Depth is the number of additional splits along a path. No IR backedge is
created. The counter measures calls to the explicit availability check.
It says nothing about total work. The function uses a generativity guard.
The external dependency uses unsafe internally. The model omits shared
owners, editable graphs, shared successors, the production folder and
publication recovery. A failing consuming operation can abandon a draft
in this experiment. Neither model proves correctness of the code that
constructs raw identities.
