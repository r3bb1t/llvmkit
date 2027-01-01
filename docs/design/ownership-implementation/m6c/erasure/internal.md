# How much can the storage layer forget?

[Runtime caller](examples/arguments.rs) · [Admission](src/arguments.rs)
· [Issuer-level mutations](internal.py)

## The runtime case

A typed tuple solves the known block signature. A destination discovered at
runtime may have a variable number of fields of different families. A
homogeneous `Vec<IntValue<IntDyn>>` cannot hold a pointer. A generic
argument provider can instead answer an integer request with an integer
and an address request with a pointer. The owner walks its runtime
signature, checks missing facts, and stores **matched fields** in order.
The provider never receives a universal handle.

The downstream trial uses production IntValue<IntDyn, B> and
PointerValue<SpaceDyn, B>. Its domain is deliberately just integers and
opaque pointers, with actual widths and address spaces. The two families
are examples of an ABI, not a proposed enum of LLVM values. It varies
arity, repeats slots, checks wrong category, width, address space and
same-brand foreign owner, and traverses the admitted sequence twice
without re-admission. No ambient owner or downcast. The list is stored
in one Vec allocated for the runtime arity. A static tuple needs no such
staging allocation. The read-only visitor uses static dispatch.

For a real dynamic branch, get the formals from the destination rather
than accepting invented parameters. Bind them to that destination and
its schema revision. The caller supplies only the missing actuals.
Consume the arguments immediately with the same writer and validate
availability on this edge. Require identical incoming values for parallel
edges from one predecessor. Preserve the existing before-publication
checks and interruption barrier. The experiment tests shape admission
and traversal in isolation. Its separate ABI descriptor cannot authorize
a branch. A broad unverified input need not even establish matched pairs.
Keep a classified malformed case or report precisely the missing relation.

## A failure inside the representation

First experiment, production base d16a033b. Run `python3 check.py`.
The driver compiles temporary copies of the actual storage module, first
unchanged, then modified at its own privacy level. A Parameter cannot be
replaced by an Actual, an integer row cannot be created from an address
pair, and an opaque read-only list cannot be mutated or extracted as
a Vec by a second function in the same module. The external caller also
cannot rewrite a Binding.

However, **inside the admitting function**, these legal rows have exactly
the same Rust type after the width marker is widened.

```text
before                         after swapping just the incoming fields
formal i32 ← actual i32        formal i32 ← actual i64
formal i64 ← actual i64        formal i64 ← actual i32
```

The mutation compiled. A separate audit observed the mismatched widths
on actual production function parameters. No corrupt IR was published.
This is a counterexample to accepting a private pair of dynamic operands
as sufficient D13 enforcement. It also explains why the public ban alone
cannot be a safety proof. Retain this failure as a control.
