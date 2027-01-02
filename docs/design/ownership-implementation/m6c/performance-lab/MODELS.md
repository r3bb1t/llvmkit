# Storage experiments

## Single-block vertical slice

[Complete Rust graph](compact.rs) · [compilation](evidence/kernel-build.txt)
· [verification](evidence/kernel-validation.txt). Run `python3 kernels.py`
with `build`, `check` and `measure` in turn. Use the same W, compiler and
reference libraries as the baseline. No output from an optimized builder
is replayed through another builder. One graph is built, traversed in
both directions, verified and printed. This is a **restricted-domain
diagnostic**. It supports the exact programs measured in kernel and
kextra. Its generality and its verifier's scope differ from LLVM's.

* One graph represents one owner, one i64 function and one block.
  A nonreused slot and owner form a persistent ID. An exclusive visit
  checks incoming permanent IDs and supplies invariant local operands.
  Separate loans use IDs. No TLS. No arbitrary marker selection.
  Entry consumes itself on return. No live local operand can outlive
  that invocation. Monotonic insertion order in the only block proves
  availability. Editing requires exclusive access outside the visit.
* The only mathematical operations are unflagged scalar i64 addition
  and literal uniquing. Addition of literal operands wraps per LangRef.
  Constant results reuse a canonical slot. All other adds insert at once.
  A graph does not publish an instruction on a fold.
* Edge coordinates are twice the slot plus role, checked before publication.
  Slots 0 and 1 belong to parameters so coordinate zero cannot be an edge.
  Rows carry two 24-byte occurrences with defining slot, previous and next.
  A definition stores its newest incoming occurrence. Duplicate operands
  are separate occurrences. Links allow removal by role without hashing.
  Return uses the same mechanism. The order here is the subset's
  structural registration order. Reordered use lists need explicit edits.
* Rows are 72 bytes, 8-aligned. Dense grows through Vec, pages uses
  256-row chunks with an extra lookup, split uses 64-byte rows and
  an independent 8-byte head column. The model stores a literal payload
  in every variant. It does not encode order-moving edits, multi-block
  structure, names, arbitrary constant expressions or variable arities.
  Retired nodes become tombstones, with no reuse or reclamation.
* Storage reserves before linking and checks every access. A dirty
  state precedes the first link and invalidates outstanding targets.
  Ordinary user unwinding after the previous completed add preserves
  it. Fault injection mid-link denies further reads and writes. Forgetting
  an emitter leaves no borrowed runtime state. The independent graph
  audit reconstructs expected occurrences and checks both directions,
  multiplicity, operand order, dominance in the subset, terminators and
  the literal table. Unit tests cover rewiring, stale targets, in-use
  deletion, dead IDs, wrong owner, overflow folding and unwind. They
  deliberately inject panics only in tests. Counters refuse exhaustion,
  the slot coordinate cannot overflow on physically addressable non-ZST
  rows, and checked storage refusal is explicit. These are experimental
  contracts. The graph-wide stamp is too conservative for D16, the
  monotonic owner/target supply is a test substitute, the oracle and
  timing/printing harness assume bounded inputs. This is not a D18
  certification or a proposal to publish those errors.

At 4096 high, native dense took 7.79 ns/request versus 64.2 in its
paired LLVM run, ratio 0.12 [0.11, 0.13]. Against the separate rebuilt
Core reference it took 7.08 versus 46.21. Pages took 10.23 and split
11.99 in their own runs. At 100k their medians were 22.60 and 33.71
versus dense 7.15. Reopening every add cost the dense model 14.17 at
4096. Literal and fold took 74.44 and 95.64 respectively. Overflow
checks on versus off were 0.99 [0.96, 1.03] at 4096 high and 1.04
[0.95, 1.10] at 100k. Other CPU activity including compilation on
separate cores overlapped this screen. These numbers establish room
for faster link mechanics. **Do not extrapolate** them to a complete
builder. A general verifier and printer, opaque calls, a variable
type, a nontrivial insertion position or an arbitrary folder can all
change optimization and work. No common end-to-end speed claim.

## Second integration

Run `bash indexed.sh build` then `bash indexed.sh` on a fresh third
tree. [Generator](fork.py) and [neighbor map](links.rs) apply only
there. This compares the same semantics in the actual crate. Index
policy 7 controls for added state. 23 recognizes a dense reverse list
when the full sequence proves slot = instruction number − base.
Point lookup checks the candidate for a hole. Repeated, sparse, reordered
or mixed edges fall back to the original hash index with inline singleton
positions. Mismatch on append or replacement rebuilds the index before
return. 39 uses a dense prefix for ordered neighbor links with a sparse
remainder. It never pads a vector to cover an arbitrary gap. 55 enables
both. A clone-bound compiler failure in the first attempt required
deriving Clone for the private backing map. This overlay inherits
production's D18 limitations, has a high-water cost under deletion
and a linear transition on the first irregular edge. In particular it
is a diagnostic for hashing and locality, not a way to defer required
maintenance to a future visit.
