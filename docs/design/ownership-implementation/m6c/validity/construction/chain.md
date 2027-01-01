# A runtime number of blocks can still end at ret

The deciding fact is **who can create another unfinished path**.
A runtime loop generating IR can keep exactly one open destination. The
current writer owns the entire remaining construction of this module.
A branch can hand it directly to the next block, even across a loop.

```text
       b.br()      b.br_loop(seed)
     ─────────► preheader ─────────► header ◄─────┐
                                       │         │
                                 cond_br_loop(c, next)
                                       │ false   │ true
                                       │         └── back to header
                                       ▼
                                 continuation ────► ret
```

In [the executable model](chain.rs) the caller explicitly requests a
loop, its first input, the computed backedge input, and which condition
takes that edge. One PHI reads `seed` on the first arrival and `next` on
later arrivals. No default and no retroactive replacement. Compare
[release verifier](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp) and
[main verifier](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/lib/IR/Verifier.cpp), methods
`visitBasicBlock`, `visitPHINode` and `visitReturnInst`.

```rust
for _ in 0..n {
    state.step(&mut b, y);
    b = b.br();
    let (mut header, z) = b.br_loop(state.get());
    state.set(z);
    header.with(|w| state.step(w, y));
    b = header.cond_br_loop(c, state.get());
    b.with(|w| state.step(w, w.constant(0)));
}
b.ret(state.get())
```

The names in this probe describe a restricted grammar. They are not
a proposal to hide a CFG transformation behind LLVM's ordinary `br`.
The terminal call returns the actual module view. Ignoring it still
leaves a completed body in storage. A forgotten header leaves a stored
preheader branch, open loop and all accepted additions. Nothing publishes
that unfinished prefix. Resumption by ID is explored in [discovery](discover.md).

## Why this is more than an unrolled example

Each new successor is fresh or the current header. A backedge cannot
bypass any earlier block. Earlier entries, including a loop parameter,
dominate later ordinary uses. A header's ordinary result feeds its own
backedge only after it exists. A private transition trait fixes the
permitted input and output phases. This is strong enough for a runtime
number of repetitions with a persistent, application-owned typed value,
getter, setter, `&mut` helper and optional closure. An arbitrary edge to
an older destination would invalidate the argument.

The model keeps one flat list of closed blocks and one open tail.
A transition pushes the new record before swapping its payload with the
tail, with no callback in between. The last operation writes a copyable
operand in an existing terminal slot and returns references to the prefix
and actual return. No allocation, counter, dynamic check, array access,
formatting, user destructor, graph walk or guard in `ret`. There is no
postponed required work. The test printer checks edge pairing separately.
The private constructors, edge encoder, operand issuer and storage fields
still form a small correctness boundary. An unrestricted implementation
with access to raw fields could break pairing. The fixture has no
independently mutable reverse uses, metadata or analysis caches.

### A failed scoped design

```rust
let old = prior.scoped(|e| build(e, 0));
let result = weak(&mut now, |e| {
    std::mem::forget(e);
    old
});
```

A callback returning `Module<'a>` proves some module is complete. The
weak control above succeeds even though the new graph remains unfinished.
Require `for<'id> FnOnce(Block<'a, 'id>) -> Module<'a, &'id ()>` with
an invariant origin. Only the owner converts that actual module into its
outward read view. No extra object or completion token for the caller.
A reusable application context would also need distinct origins for
simultaneously retained outputs. This result covers fresh openings.

### No-panic boundary

The driver catches a deliberate callback panic **after** a successful
write, resumes and checks that both adds survived. Separately, a
`Vec::<u32>::reserve(usize::MAX)` control panics and `try_reserve` detects
the bad capacity. Ordinary allocation assumes representable storage
and available memory. Do not feed untrusted sizes into a panicking
reserve. A fixed LLVM operand-count limit, an exhausted ID space and an
interrupted publication need independent treatment. The restricted
vectors here still assume representability. No claim is made for
unbounded inputs or for the printer's test assertions.

At production source `e9b0f0af`, rust-analyzer resolves these three
lookups from the repository root.

```sh
ra def crates/llvmkit-ir/src/ir_builder.rs 12830 21
ra def crates/llvmkit-ir/src/ir_builder.rs 12833 27
ra def crates/llvmkit-ir/src/ir_builder.rs 10751 60
```

Follow [return admission](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L12704),
[append](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L12639)
and [operand room](../../../../../../crates/llvmkit-ir/src/instr_types.rs#L1188).
Production return still has independent admission and publication paths.
See [the write audit](publication.md).

Run `python3 trial.py chain` and `python3 trial.py chain stable` here
against the same production source. Rust 1.96.0 and 1.101.0 each reject
6 controls, covering a premature return in this header phase, writer
reuse, foreign value, wrong result, substituted callback output and
wrong internal successor phase. Each compiler produces 8 parsed and
verified modules. The direct and scoped IR is byte-identical at 0, 1,
3 and 64 repetitions. The driver checks operation counts and folded
zero additions. A constant condition parameter may make the generated
loop infinite for some inputs. Structural validity permits that.
