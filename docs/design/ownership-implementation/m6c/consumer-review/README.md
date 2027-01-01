# Consumer API investigation

**Offline visual guide** · [ZIP](review.zip) · [Print edition](guide.pdf)
· [HTML](review.html). Download the ZIP and open `index.html` after extraction.
Raw GitHub HTML can display the source. Use the PDF for inline reading.

Start with the [recommendations and future reference](REVIEW.md).
The [burden inventory](inventory.md) links current limitations to the
consolidated baseline. [Refusal audit](fallibility.md) gives the counterexamples.

Independent research on [3f43565b](https://github.com/r3bb1t/llvmkit/tree/3f43565b).
The [consolidated specification](../architecture.md) remains in force.
Only this isolated study changes. No production or M7 work.

## Replay

From this directory use Rust 1.96.0 with rust-analyzer, rust-src and rustfmt,
Python 3.12 and LLVM 22.1.4. Keep the Cargo registry available. Use an
executable temporary directory and a fresh Cargo target outside this tree.
Do not disable assertions. Set LLVM_AS, LLVM_OPT, LLVM_LLI and LLVM_USELISTORDER
if tools do not have the `-22` suffix. The execution oracle uses little-endian
x86-64 Linux. See [provenance](UPSTREAM.md).

```sh
export RUSTUP_TOOLCHAIN=1.96.0 PYTHONDONTWRITEBYTECODE=1
python3 production_lsp.py
python3 oracle.py
```

## Checkpoints

* [Workspace navigation](evidence/production.txt) uses the existing M6C
  JSON-RPC driver. rust-analyzer reported watcher and cyclic dev-dependency
  warnings. Counts include tests and are navigation observations only.
  Field projection exposes owner, mode, capability and result projection.
  `typed_load` takes three type arguments and `zext` four, even though
  inference can supply some of them. A spelling change cannot remove
  a mathematical distinction enforced by trait selection.
* [LLVM controls](oracle.py) passed. Distinct unnamed definitions can be
  emitted immediately. Even a statically legal exact name can collide with
  another definition or a data symbol. A declaration followed by a definition
  needs one shared object. Printing both at the same name fails. An alias
  byte store changed the following i32 read from 0 to 7, raw and optimized.
  Its typed access interpretation survived. Its memory contents did not.

## Arithmetic and declaration slice

* [Downstream frontend](examples/program.rs) and [symbol/identity cases](examples/symbols.rs)
  drove the first API. [Compiler verdicts](evidence/numbers.txt),
  [actual initial hovers and completions](evidence/initial-editor.json),
  [program IR](evidence/program.ll), [symbols IR](evidence/symbols.ll).
  The caller uses the same helper with static and exact runtime widths.
  Checked release and debug, LLVM assembly, use-list checks, verification,
  raw and O2 execution gave 94 and 42. The first snapshot predates memory
  methods. Re-run the editor probe for the final surface.
* [Declaration and step navigation](evidence/hooks.txt).
  rust-analyzer found no ordinary references to next_function_param.
  Source inspection found it in the tuple expansion in function_signature.rs.
  Do not conclude it is unused. The production function_declaration_authority
  release test confirmed validation can refuse **after** publication.
* An integer source spelling selects one canonical mathematical key.
  Even function identity lookup compares normalized parameter and result
  keys. Inline const checks fail at monomorphization. Metadata alone admits
  bad-width examples. A distinct RHS i32 fails for i64, and so does a
  bare 7 in this trait design. Keep native suffixes and explicit exact bits.
  An emitter reborrow from &mut Block admits arithmetic. Only Block offers ret.
* The isolated package uses a textual transcript with real owner, function
  and point distinctions and a small scalar constant folder. It deliberately
  omits production interners, verifier, full structural registration and
  total storage. It is not D18 certification. It uses no unsafe code.
  Vec, formatting, counters and recursive type rendering remain harness costs.
  Its diagnostic Source has no public constructor, inverse or lookup.
  Private wiring requires a library-only key.

```sh
python3 hooks_lsp.py
cargo test --manifest-path ../../../../../Cargo.toml --release --locked -p llvmkit-ir --test function_declaration_authority
cargo fmt --all -- --check
python3 controls.py
python3 editor.py
python3 replay.py
```

The example package has its own Cargo.lock. Use a distinct target for
workspace tests. The editor script writes the rust-analyzer version then JSON.
Use `replay.py --record` only when intentionally updating the snapshots.

## Typed memory and shape slice

[Pointer rules](pointers.md) · [selectors, pointer slots and nested arrays](examples/records.rs)
· [global and indirect callers](examples/calls.rs) · [vectors and FP](examples/vectors.rs)
· [editor log](evidence/memory-editor.json) · [compiler controls](evidence/memory.txt).

Replay with the commands above. Both build profiles passed. LLVM raw and
O2 execution returned 55 for the record harness, 125 for calls, 18 for
the fixed vector. The scalable comparison and non-native declarations
were verified only. Go-to-definition on OFFSET navigated to the derive
and its invocation. Associated completion included HEADER and COUNT.
The hint for a record pointer includes Struct and Point. The derive does
not provide perfect source-field navigation.

## Real readers, step and recovery

```sh
python3 real.py
python3 editor.py --real
cargo test --locked --release --manifest-path ../../../../../Cargo.toml -p llvmkit-ir --test function_declaration_authority
cargo run --locked --release --manifest-path ../../../../../Cargo.toml -p lifter_session
```

[External reader](current.rs) compiles against the actual locked release
libraries. It consumes an AddInst, counts roles from Classified, swaps the
admitted pair and reconstructs the add. The result is 42 under both LLVM
runs. Its private verified-sum adapter shows direct iteration over a fixed
pair. Passing imported unverified IR to that adapter or a value to the add
reader was rejected. The unverified path parses the actual record output,
walks two address roles of increment and verifies independently. This
distinction is required even if both observations look read-only.

[Recovery log](evidence/recovery.txt) · [step source](../../../../../crates/llvmkit-ir/examples/lifter_session/src/main.rs)
· [probe](resumption.rs) · [actual result](evidence/lifted.ll) ·
[proposed external caller](examples/session.rs).

Run the original program first. In a separate temporary copy, the driver
adds an application-owned pending assignment and a real refused instruction
after the first add. The original increments pc **before** the operation.
After failure pc was 4 and the instruction count rose from 4 to 6. A
prediction of one new instruction failed. The prefix shows both loop PHIs
and exactly one sum. A register read had introduced the other PHI. The
worker restored the cursor and completed the pending variable assignment,
then ran the unchanged remainder. Both versions ended with nine
instructions, byte-identical verified IR and result 15 raw and optimized.
This is a fault-injected example. No change was made to the original source.

The session prototype separately tests a movable owner, typed .id(),
one readmission, a failing downstream notification and no duplicate add.
The local variable probe is limited to one straight line. Empty cannot be
read. Explicit poison and initialization produce a readable local.
It is a surface experiment, **not** a new SSA implementation. The edge
grammar has one guaranteed predecessor and one declared parameter. Its
join has no second incoming route. It rejects reopening as a plain entry
after an abandoned join. General resumption needs existing graph-owned
point and seal evidence.

## Frontend, large signatures and variadics

[Runtime declarations](examples/frontend.rs) · [large and runtime call sites](examples/signatures.rs)
· [emitted call IR](evidence/signatures.ll) · [all editor requests](evidence/editor.json)
· [compiler controls](evidence/compiler.txt) · [oracle results](evidence/execution.txt).

Replay the earlier commands plus `python3 order.py` on POSIX. The real
16-element tuple compiled and the 17th failed E0277. The alternative
uses a type list of runs flattened into **separate** LLVM parameters.
The named projection hovers as PacketArgs. Compare it to the expanded
tuple or the growing More<More<…>> chain. The latter is a useful internal
implementation, a poor public vocabulary. Runtime lists accept only
admitted call inputs and offer no universal getter. The demonstration
fixes i32 as the return of the discovered signature. The frontend parses
runtime names, selects one of three supported ABIs and chooses an
arbitrary legal extension width. It is not a general ABI parser.

LLVM 22.1.4 accepts the custom bundle in the verifier. On this host lli
reports "cannot lower calls with arbitrary operand bundles: review".
The 133 execution uses the separately emitted `-- plain` variant. The
bundled example is verified only. Independently, [order.py](order.py)
reduces a use-list tool failure. Using %arg succeeds, repeating %callee
as the bundle input assembles and verifies but the order tool aborts
with "use-list order changed". Both are legitimate roles. Preserve both
occurrences. Do not special-case the operand away.

The benchmark list implementation identifies different groupings by
different Rust types. Production must canonicalize the flattened signature
across tuples, named schemas and list groupings, preserving additional
nominal access contracts separately. The test only binds matching
groupings. Large arrays by value and recursive packet formatting would
also need replacement before D18 acceptance.

## Retention and costs

[Fallibility audit](fallibility.md) · [cross-visit consumer](examples/retained.rs)
· [signed wide arithmetic IR](evidence/retained.ll) · [samples and optimized IR](evidence/costs.txt).

```sh
python3 costs.py --real  # workspace target
python3 costs.py         # separate isolated target
rustfmt --edition 2024 --check current.rs resumption.rs metrics.rs leaf.rs
```

The latter cost probe needs curl and tar or a local STATS_ALLOC_CRATE
archive and tar. Results include all caller samples after one warm-up,
rotating order across 102 public projections per compilation. Timings
include rustc startup and metadata loading and exclude the library build.
The ten replayed cases pass both profiles. The 56 external snippets
include eight acceptances, 39 type rejections and nine const-evaluation
failures requiring code generation. Earlier snapshots remain historical.
The later editor log supersedes them for the current prototype.

## Attached vs local bindings

[One initialized slot](examples/attached.rs) · [result](evidence/attached.ll).
This follow-up resolved an ambiguity in the earlier ergonomics experiment.
The automatic component belongs to the function from the start. In this
limited model consuming the fresh function claims it and initializes the
single variable before ordinary emission. The owner retains the authoritative
slot after mem::forget. Plain resume, a wrong function, a second claim and
an incompatible assignment fail. An application never restores a binding
from copied internal storage. The dynamic math loops instead use ordinary
Rust locals. They require no attachment. The local poison test is separate.
The corresponding production direction is in [the reference](REVIEW.md#local-variables-and-graph-owned-ssa).

## Visual reproduction

Using Python with Pygments 2.21.0, Playwright and local Chromium, run

```sh
python3 visual.py
python3 visual_check.py /tmp/llvmkit-review.pdf
```

Run the check without a PDF path to skip screenshots and print output.
The script loads the standalone document from memory with networking
disabled. Each of twelve examples is checked at 390×840 and 1440×940.
Use the menu to switch chapters. Select a green line to see the actual
hover. The inspector menu contains recorded navigation and type hints.
The recovery chapter has a real execution log instead of an editor probe.
The printable companion uses one chapter per page. The ZIP contains
exactly the HTML file as index.html. No network assets or hosted services.
