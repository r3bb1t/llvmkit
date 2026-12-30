# A single BasicBlock through termination

An isolated Rust experiment based on the [switch checkpoint](https://github.com/r3bb1t/llvmkit/tree/474942e6960ca72c4a032b5c60c9d30866882ba8/docs/design/ownership-implementation/m6c/experiments/switch-probe).
Start with [the loop example](examples/loop.rs) and [the inferred types](results/hover.txt).
The model owns a small in-memory graph. This is a feasibility study outside the
llvmkit workspace.

**Historical behavior.** This probe requires explicit sealing before
`Function::finish`. The [subsequent design decision](../../README.md#finishing-a-function)
allows that operation to close the remaining predecessor lists. Keep this
difference in mind when reading [the loop example](examples/loop.rs).

## The question

Can a block start as one ordinary Rust object, acquire predecessors after its
body ends, branch to itself, and remain usable through separate function loans?
The experiment asks when a caller must split the object explicitly.

```rust
let header = f.append_block()?;
let exit = f.append_block()?;
entry.br(&mut f, &header)?;

let header = header
    .cond_br(&mut f, again, ThisBlock, &exit)
    .map_err(|e| e.reason)?;
let exit = exit.ret(&mut f, 42)?;
```

The same name after termination denotes the same block identity at a new Rust
type. It remains a legal destination until sealed. Attaching a second
terminator or obtaining another body writer is a type error. The short
example propagates errors and abandons its draft. The `conflict` driver
recovers the original block on a failed conditional branch and retries.

## How a loop works

Using `&header` directly in a consuming call on `header` fails with E0382.
`ThisBlock` means the source of the current terminator. It carries no ID or
separate lifetime. A block with a PHI can use `ThisBlock.incoming((arg,))`.
The argument tuple must match the source block's signature. The marker is
interpreted at attachment. It cannot serve as a persistent reference to a
particular block.

Only the joint owner of the body and open predecessor list accepts a
relative destination. Entry, a body separated from its label and a body
whose predecessors were sealed cannot use it. A switch may use the marker
as its initial default. When extending a switch later, borrow the current
destination normally, including for a new edge back to its own block.
Accepting the marker in that later call would allow bypassing a seal.

| State of the block | Legal operations |
| --- | --- |
| `BasicBlock<'f, P>` | Borrow a writer, accept predecessors, consume the body with a terminator, seal incoming edges or split. |
| `BasicBlock<'f, P, Terminated>` | Accept predecessors, supply PHI values or seal. |
| `BlockBuilder<'f>` | Finish a body after sealing first or splitting. It needs a separate open destination to branch to. |
| `BlockLabel<'f, P>` | Receive edges independently of the body. Seal when discovery is complete. |
| `BlockId<'f>` | Keep a copyable identity for queries. |

A plain target accepts `&block`. A target with PHIs requires
`block.incoming(values)`. `add_phi` changes the signature while preserving
body state. An earlier edge with missing values prevents sealing. A failed
seal returns the block for repair.

## The worklist tradeoff

A homogeneous map cannot contain both `BasicBlock<'f>` and
`BasicBlock<'f, (), Terminated>`. Also, Rust cannot move an owned block out
of a map through `get_mut`. See the `uniform_map` and `borrowed_map_move`
diagnostics. Remove a block from its worklist before consuming it. The
`one_loop` example uses different typed collections before and after the
transition.

If labels must stay available throughout construction, split at creation.
The `one_map` example keeps a single stable label map, with separate bodies
for pending work. A destination can then be looked up without first asking
whether it is the source. This is useful in dynamically discovered graphs.
The model exposes no public constructor for recombining mismatched halves.

## Reproduce

Use Python 3 and rustup. The locked dependency needs registry access unless
cached. The captured stable compiler was 1.101.0. Use that explicit version
if your stable alias has moved.

```sh
cargo +1.96.0 run --locked --example loop
cargo +1.96.0 run --locked --example switch
python3 check.py 1.96.0
python3 check.py stable
cargo +1.96.0 fmt --all -- --check
cargo +1.96.0 clippy --locked --all-targets -- -D warnings
```

These commands use the isolated model based on the
[`474942e6` switch checkpoint](https://github.com/r3bb1t/llvmkit/commit/474942e6960ca72c4a032b5c60c9d30866882ba8).
The [1.96.0](results/1.96.0.txt) and [1.101.0](results/1.101.0.txt) logs
report the controls adapted to request `.split()` and the additional
single-block controls. Each pair compiles a valid downstream program and
checks the diagnostic class for a closely related invalid program. The
captured examples in `results` include selected source pairs and diagnostics.
The complete set is generated by [check.py](check.py) and
[single_cases.py](single_cases.py) under `target/<toolchain>/fixtures`.
The captured diagnostics use `$SYSROOT` for the local toolchain directory.
The separate [weak comparison](weak.rs) deliberately admits a stale target.

## Limits

- [The driver](src/single.rs) tests ordinary and scoped creation, helpers
  that borrow a writer, typed self-edges, parallel edges, late PHI inputs
  and growing switches. A fresh caller-owned guard brands each function.
  The probe forbids unsafe code in its own Rust sources. The external
  generativity 1.2.1 guard macro uses unsafe internally.
- The model signature is `(i32, i64, i1) -> i64`. It models one possible
  condition, literal returns, a narrow integer addition, branch and switch
  edges. The addition stores the literal operand of an add to the unique
  i64 argument. It tests short loans and persistent result IDs. It does
  not implement general SSA operand admission or folding. PHI tests cover
  incoming obligations and signatures, not computing PHI results.
- The graph still checks duplicates, incompatible PHI values for parallel
  edges, missing late values, unfulfilled construction obligations, storage
  growth and checked record access. Safe Rust permits forgetting a handle.
  Function completion is a construction check, not an LLVM verifier. The
  prototype's error types and method spelling are provisional.
- No additional block brands or runtime identity comparisons are used to
  resolve a relative branch. The measured layout is specific to x86-64 Linux.
  This experiment does not establish production performance, arbitrary
  editing, interruption-safe publication, or wider soundness.
