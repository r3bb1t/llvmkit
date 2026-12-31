# Can a constructor return an unfinished job?

**The lifter must be self-contained.** The [example](factory.rs)
tests one way to provide `Lifter::new(input)`. Its caller supplies
input and keeps an ordinary owned object. The application manages
the builder and its domain state. The trial uses a map and a cursor
over toy input bytes. It does not lift machine code.

```rust
let mut a = Lifter::new(vec![1, 2]);
let first = a.step().unwrap();
let saved = a.snapshot();
let second = a.step().unwrap();
let module = a.finish();
assert_eq!((first.doublings, second.doublings), (1, 2));
assert_eq!(module.lookup(&saved), Some(1));
```

```text
             owned job, movable between calls
          ┌─────────────────────────────────────┐
          │ module builder + typed map + input  │
          └─────────┬─────────┬───────────┬─────┘
                  step     snapshot      step
                   &mut       &           &mut
                   └── live values stay inside ──┘
                              │
                       saved ID can leave
```

The [previous failure](README.md#returning-unfinished-work) concerned
returning a builder tied to a local guard. That failure still stands.
Here the factory creates an owner and initializes its contents together.
The owner gives the application temporary access to those contents.
The application can also finish the build and take the module out.

## One report per source instruction

The [client](factory.rs) tries two sources for the same operation.
`lift_one(&decoded)` borrows a decoded operation from the caller.
The earlier `step()` control reads a byte from the toy stream. Both
call `record` and update the same typed state. The toy operation
doubles the current value a requested number of times. The report
contains the source index and count solely to check ownership.
Zero is a valid operation. Only the end of the stream yields `None`.
The trial does not implement branch lowering or prescribe event fields.

```text
source operation       double the value twice
                       ├── stored semantics → updated typed value
                       └── returned facts   → source offset, count 2
```

Run [the reproduction commands](README.md#reproduce) against production
sources at [bec7b9a9](https://github.com/r3bb1t/llvmkit/commit/bec7b9a9).
The [separate caller](check.py) drops a local decoded input, reuses
another input for a later operation and reads the earlier reports
after completion. A [linked LLVMKit check](main.rs) asks the real
builder to double a value twice. With literal 3 the verified IR
returns 12 with zero adds. With a function parameter it contains two
`add i64` instructions. Both results resolve as typed integer IDs.
This follows the [LLVM builder's folding contract](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h#L1403-L1410).
The linked check and the owned-job model are separate experiments.

[bin_lift's step](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs#L68-L76)
borrows a [decoded view](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/insn.rs#L14-L23)
and a backend. The proposed lifter keeps the backend private.
[Mergen's liftBytes](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass.hpp#L453-L463)
performs the decode internally before invoking its semantics handler.

[bin_lift's transfer](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/lifter.rs#L10-L27)
and [events](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/event.rs#L29-L55)
illustrate possible facts. [Mergen's conditional handling](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/Semantics_Helpers.ipp#L311-L329)
illustrates why direction and destination must be distinguishable.
When both paths reach the same address, the next address can be known
while the condition remains symbolic. A report of this visit also
does not prove that the branch has the same outcome on another path.

## What the library and application each supply

The library offers a generic owner. The application defines the data
that travels with its builder. In the example `Work<'id>` holds
`ModuleBuilder<'id, Lifted>` and `State<Integer<'id, Lifted>>`.
The state is generic in its value type. A small
[generic associated type](https://doc.rust-lang.org/reference/items/associated-items.html#associated-types)
describes that relationship to the owner.

```rust
impl Family for Application {
    type Work<'id> = Work<'id>;
}

fn step(&mut self) -> Option<StepInfo> {
    self.work.with_mut(advance)
}
```

`advance` is an ordinary function taking `&mut Work<'_>`. It can do
many operations and borrow the block builder repeatedly. The same
function runs under `ModuleBuilder::scope`. A read-only visit uses
`with`. A local integer can stay in the map across visits. If it must
leave the owner, `save` produces a role-typed ID. Resolving it in
another job of that role checks the instance.

The cost in API design is a scoped call at the boundary of each visit.
The application can put that call inside a method or wrap a whole pass.
The caller cannot extract a live integer or independently borrow a
builder and carry it out. Use the [direct entry](handoff.rs) when
straight-line access to those values in the caller is important.

## Why the storage boundary matters

In [the model](scope.rs), `Owned<F>` stores a private
`Bundle<'static, F>`. The lifetime parameter represents a brand.
No reference is extended. Separate jobs share this private storage
type. Treating the stored lifetime as proof that their owners match
would be wrong.

* The identity module can unwrap the owner. It cannot reach the
  bundle's fields.
* The bundle module can reach the contents at an abstract lifetime.
  It cannot unwrap the outer owner or create a key.
* Initialization, reads, writes and completion use
  [higher-ranked bounds](https://doc.rust-lang.org/reference/trait-bounds.html#higher-ranked-trait-bounds).
  A callback must work for any identity. It cannot assume the private
  storage lifetime or equate it with another visit's identity.

Run [the reproduction commands](README.md#reproduce) against production
sources at [bec7b9a9](https://github.com/r3bb1t/llvmkit/commit/bec7b9a9).
The [driver](check.py) builds the factory as a separate crate using
the standard library and the experimental model. The client keeps
unfinished jobs in a vector, changes their order and completes them.
It also borrows input from the caller in a separate control.

The driver then compiles the factory as an application library and
builds a separate caller that imports the application's lifter,
decoded input and report types. The caller starts a job in a helper,
returns it unfinished, saves a result and finishes it after further
steps. The builder model is a transitive
dependency. The caller never names the construction lifetime.

| Deliberate change | Compiler or runtime result |
| --- | --- |
| Access the job's private work from the separate caller | E0616 |
| Call `lift_one` after `finish` consumes the job | E0382 |
| Use another live job's operand or put it in the local map | E0521 |
| Swap the builders alone or the application states alone | E0521 |
| Export a live integer, extract unfinished work or cast a live integer to `Any` | Lifetime error |
| Require an owner borrowing local input to be `'static` | E0597 |
| Reach through either private storage boundary | E0616 |
| Combine separate owners as if they shared one identity inside the identity module | E0521 |

**Negative control.** The driver changes the inner visit to accept
the stored lifetime directly, leaving the public `with_mut` bound
intact. An injected internal helper can then pair two jobs under one
identity. Copying a slot from B into A makes A evaluate to 12 in
place of 24. This happened only in the deliberately weakened model.

The trial covers one append-only block and fixed-width integer
addition. It provides evidence for these specific ownership rules.
The existing raw-slot counterexample inside integer storage still
applies. General availability across blocks, editing, arbitrary state
families, destructor behavior and integration with LLVMKit's current
`'static` module brand still need review.

## Reference points

* [Mergen creates its lifter inside its factory](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterStages.hpp#L14-L24)
  and [retains application state](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L156-L164).
  [bin_lift lends a backend at each step](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs#L69-L80).
* [LLVM ORC](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/ExecutionEngine/Orc/ThreadSafeModule.h#L111-L137)
  pairs ownership with visiting and consuming operations. ORC uses
  locking. This single-threaded experiment relies on Rust borrows.
* [qcell's scoped owner](https://docs.rs/qcell/latest/qcell/struct.LCellOwner.html)
  illustrates a fresh lifetime at callback entry. The persistent
  package and its internal controls are local experiments.
