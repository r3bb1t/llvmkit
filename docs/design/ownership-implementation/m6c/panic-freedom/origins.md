# Four references, three tree invariants and a cleanup edge

Run `python3 origins.py` with rust-src for Rust 1.96.0. On
x86_64-unknown-linux-gnu, rustc ac68faa20, LLVM 22.1.2 inside rustc,
the [original publication kernel](../publication/kernel.rs) at 23ae5804
produced the following results at `-O -C overflow-checks=yes`.
This is the host compiler. LLVM 22.1.4 checks the emitted client IR separately.

The script first decodes each panic's actual string and serialized
caller location from the optimized artifact. Then it repeats the build
with line tables and follows the inline chain. The first debug line is
zero for one assertion, so relying solely on debug metadata would miss
its source. One other identical predicate occurs as a debug assertion
at a different line. All line numbers below refer to the pinned sources.

| Source in the old experiment | Exact source in Rust alloc | Failure condition | Can the public caller trigger it? |
|---|---|---|---|
| `kernel.rs:148` map entry, vacant insertion, root split callback at `map/entry.rs:417` | [node.rs:694:9](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/collections/btree/node.rs#L694) | `edge.height != self.height - 1` | Root splits are reachable. The mismatch requires a broken tree invariant. |
| Same entry, recursive insertion at `node.rs:1075` | [node.rs:1027:9](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/collections/btree/node.rs#L1027) | `edge.height != self.node.height - 1` | Internal insertions are reachable. The child cannot have the wrong height under the same invariant. |
| Same entry, internal split via `node.rs:1035` then **edge** move at `node.rs:1297` | [node.rs:1876:5](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/collections/btree/node.rs#L1876) | `src.len() != dst.len()` | Internal splits are reachable. The two lengths are algebraically equal. |
| Compiler-generated cleanup of `Body::publish` at `kernel.rs:126` | [Tail::drop](../publication/kernel.rs#L92) invoked from the unwind path, unwinding again to `terminate` | A second unwind in cleanup reaches `panic_in_cleanup` | Requires both an initial unwind in the armed interval and another in cleanup. It is not a fourth validation predicate. |

## Reachability argument

The only insertion in question uses a private derived total order on
`Input` and lists of integer indices as payloads. There is no user
comparator, destructor, reentrant map alias or public tree constructor.
Assume the Rust library meets its documented contracts and valid
allocator behavior. This is a source argument for this instantiation,
not a formal proof of the standard library.

* All leaves start at height zero. A split returns nodes at the same
  height as the split node. Ascending one link finds its parent one
  level higher. An internal split preserves that relation. Promoting a
  split root creates a parent exactly one level higher, with room for
  the first separator. Both subtractions are from a positive height.
* At a full node let L be the old length and i the promoted key index.
  The new length is L − i − 1. The source edge range
  `i+1..L+1` contains L − i elements. The destination contains
  `new_len+1` elements, also L − i. The script checks all 12
  legal insertion positions for the pinned capacity 11. The bounded
  arithmetic does not depend on the number of graph nodes.
* In the normal kernel the explicit fault hooks are compiled out.
  Rollback keys and values have no user code. The tail destructor
  reenters BTreeMap removal, including rebalancing, and list removal.
  With valid map and list invariants and successful ordinary allocation
  there is no identified initiating unwind or second panic. In the
  injected build the first unwind is real. The earlier caught tests
  exercised completion of cleanup, not its double-panic edge. No claim
  that an arbitrary destructor can safely unwind twice is possible.

These findings retract any inference that four panic references meant
four demonstrated caller-triggerable defects. They also show that a
four-reference count **understates** the review surface. The optimized
caller does not inline every cleanup or allocation callee. The new
experiment should remove both tree insertion and dependency on a
rollback destructor from the critical interval, then inspect the
whole reachable path.

## Additional edges missed by the original four-reference metric

The original count matched calls to `core::panicking::panic*`. It
misses **six more direct sites** in this very body. The second pass
in `origins.py` matches all six debug chains back to kernel.rs:148.
`gate.py` follows a further hazard through cleanup. These are separate
from the four reported sites.

| Site on Rust 1.96.0 | Failure test and reachability |
|---|---|
| `slice_index_fail` × 3, node.rs:1232 via :1259 and :1295, then :1299 | New key slice on leaf and internal split and new edge slice on internal split. With the full 11-key node, middle 4, 5 or 6 implies 4–6 right keys, 5–7 edges. These fit 11 and 12 respectively. |
| `Option::unwrap_failed`, map/entry.rs:416 | The split callback is reached through the occupied-tree handle under exclusive access. It cannot observe an absent root. |
| `Option::unwrap_failed`, node.rs:240 | New internal height is child height + 1. A height of usize::MAX would already require more live nonzero nodes on a single path than could coexist in this address space. |
| `llvm.trap`, btree/mem.rs:22 via node.rs:602 | std's replacement guard aborts on unwind while transferring the old root. It needs a prior unwind in the closed root change (including allocation). Ordinary allocation failure on this target terminates separately. Do not promise recovery if allocation failure unwinds on a different runtime. |
| `panic_fmt` via Tail::drop → remove_leaf_kv → node.rs:1360 | Choosing a sibling after ascending found neither left nor right key in the parent. A valid internal parent at this point has at least one key. Root collapse is handled separately, and the root itself cannot ascend. The path also requires entry into rollback. |

The old model's closed order and payload types matter to these
arguments. They do not prove general BTreeMap panic freedom. In
particular, Ord implementations can contain downstream code. The new
write removes this set of operations entirely.
