# From integer operands to a published instruction

This checkpoint separates diagnostics from timing. All byte counts are
on the measured x86-64 ABI. [Source provenance](UPSTREAM.md).

## The path

* `src/main.rs` ordinary calls `IrBuilder::int_add` with two permanent
  typed IDs. The implementation converts each through operand traits,
  checks owner/liveness and type, looks for constants, gives the folder
  its chance, rejects illegal flags or incompatible insertion state where
  applicable, and builds binary data. Names take a separate path. A
  protected position amortizes availability and the retained-pair path
  also carries exact width equality. Follow [production navigation](evidence/production-lsp.txt).
* `int_binop_values → link_instruction` prepares and enters publication,
  including freshness bookkeeping and the interruption guard.
  `instruction::push_instruction` creates a fresh context value and
  registers every structural reference. `ValueSlot` is already a word,
  without a repeated public owner. An add does not intern a fresh type.
  `Context::push_value` reaches a growing bucket arena. Access to an
  earlier value can entail a slot lookup, bucket access and interior
  storage. `Context::add_use` reaches `UseList::push_front` twice, even
  when both arguments are identical. Iterate the backing slots in reverse
  for newest-first order. No shift of the vector prefix.
* Below 32 slots, removal can scan. On reaching 32, construct a hash
  table of positions by edge. Each distinct entry carries a vector.
  New distinct users keep allocating tiny vectors. In high, each new
  instruction also becomes the single-use source of the next. In
  independent, both inputs acquire large indexes. In bounded, almost
  every result gets two uses, generally in one vector. Repeated has
  multiplicity two at one user, with short lists. The ordered block
  sequence independently hashes each slot into a doubly linked list.
  `KeyedList::push_back` even attempts removal first. Moving an existing
  instruction needs different evidence from installing a fresh one.
* LLVM's `CreateAdd` gives the folder a chance, then constructs a
  `BinaryOperator` with two fixed uses coallocated immediately before
  the user. On this ABI, 72 + 2 × 32 = 136 requested bytes. Each use
  carries operand, user, next and a pointer to the incoming link. Setting
  an operand updates the two sides. Head insertion and removing that
  occurrence take constant link work. The instruction itself is an
  intrusive list node. It needs no separate map for its neighbors.
  Insertion records the parent. Named values interact with a value
  symbol table. `LLVMContextImpl` shares immutable types and uniques
  constants. A PHI can grow hung-off storage, including predecessor
  data. A call knows its allocation size at creation. Fixed-size
  coallocation and direct links are separable from C++ object identity,
  pointer tricks, manual destruction or missed release assertions.
  The reference never checks Rust's ownership, persistent identities,
  publication recovery or fallible admissions.

## Reproduce

```sh
# additional isolated copies from the starting checkout
python3 fork.py --layout >"$W/basepath"
(cd "$(cat "$W/basepath")" && cargo build --release --locked --bin layout)
"$CARGO_TARGET_DIR/release/layout" >"$W/layout0"
bash variants.sh build
bash diagnostics.sh
bash variants.sh
bash integration.sh
```

Read [fork.py](fork.py) before running. Two fresh unshared trees are
created under W. Use a fresh W for reruns, never overlay a previous
copy. The layout probe only adds diagnostic functions. The second copy
also adds [these private alternatives](inline.rs). Set LK_ABLATION
through the worker. Bit 1 stores a single edge inline. Bit 2 stores
a single position per distinct indexed edge inline. Bit 4 uses a fresh
append for a new instruction. 7 combines these. 0 controls for the
new enum and mode checks. **8 is a deliberately incomplete control**.
It retains registration and iteration but disables indexed removal.
It can make adversarial deletion quadratic. No proposal to ship the
switches, mini-vector, wildcard insertion (valid insertion positions
come from partitioning the slice), global configuration or inherited
panic sites. There is still a vector allocation on the second use.
Single-job builds on separate cores overlapped parts of isolate.

## Measured dynamic work

[Callgrind + DHAT raw output](evidence/profiles.jsonl), one process per
cell. Linux denied the self-only instructions event. No physical cache,
branch or stall counts. Separate Valgrind 3.24.0 diagnostic build
uses rustix/use-libc for the harness clock because the direct vDSO
backend failed under emulation. No changes to production IR code.
`yes` means inclusive, `no` self. Event columns in JSON include executed
guest instructions, data reads and writes, simulated misses and branches.
D1 and I1 are 32 KiB 8-way, LL 32 MiB 16-way, lines 64 bytes.
The simulator does not model this particular host or wall time.

| High 4096, release | Guest instructions / add | Reads | Writes |
|---|---:|---:|---:|
| Ordinary int_add inclusive | 2900 | 732 | 608 |
| int_binop_values | 2579 | 649 | 549 |
| link_instruction | 1939 | 472 | 403 |
| push_instruction | 1410 | 336 | 302 |
| reverse list push_front | 912 | 220 | 155 |
| context push_value | 226 | 47 | 80 |
| block append | 438 | 111 | 79 |
| begin_publication | 25 | 5 | 5 |
| Combined copy int_add | 2352 | 617 | 536 |
| Combined reverse list | 348 | 96 | 76 |
| LLVM default insertion helper alone | 136 | 39 | 25 |

Counts use matched symbols, including the final return where shared.
Rows nest. Never sum them or equate LLVM's inserter to an entire add.
The inclusive named path used 4873 instructions/add. High 16384 still
used 2876 (reverse 917). Bounded 4096 used 2326 (357), independent
3132 (1144). Increased time per operation without increased instruction
count is consistent with increasing cost per access. A timing knee
alone cannot identify a cache or TLB boundary.

Heap columns by first matching stack category in profiles.py are
allocated blocks and bytes, blocks and bytes live at global heap peak,
blocks and bytes remaining at exit. DHAT measures requested memory
including resizes, excluding allocator metadata. Grouping depends on
inlining, stack depth and symbols. Use totals across categories for
whole process comparisons, including initialization, verification,
printing and teardown.

| 4096 high | Allocations / add | Allocated B / add | Peak live B / add | Reverse allocations |
|---|---:|---:|---:|---:|
| LLVM | 1.03 | 316 | 237 | included with user |
| Production | 3.04 | 1563 | 1129 | 8216 |
| Combined copy | 1.04 | 1435 | 1001 | 24 |

The 8192 fewer requests saved 524336 allocated bytes. The arena alone
accounted for 2741760 requested bytes in both Rust variants, the
ordered map category for 573792. Bucket slack matters. Removing two
tiny allocations does not make the graph dense.

## Layout

[Production](evidence/layout-production.txt) and [overlay](evidence/layout-variant.txt)
are compiler measurements. A 24-byte binary payload shares a 96-byte
discriminated union with 88-byte callbr and 80-byte invoke data.
InstructionData is 184 B including parent, match state and optional
metadata/debug containers. ValueKindData rounds this to 192 B. ValueData
is 320 B aligned to 16, including an optional name, type, location and
72 B of publication-protected use storage. Offsets show eight terminal
padding bytes in production. The overlay consumes that slack and
reorders fields. No address-stability or ABI assumption. Moving rare
payloads out of line alone leaves 160 B global and 144 B constant payloads
as alternative size floors. Split at the value level too. See
[LLVM sizes](evidence/environment.txt) for the corresponding base
objects without trailing operands.
