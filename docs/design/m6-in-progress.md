# M6 implementation checkpoints

Use the [consolidated specification](ownership-implementation/m6c/architecture.md)
for future work. The results below are evidence for their recorded scopes
only. D18 remains mandatory even on paths with earlier passing checks.

The [M6C research handoff](m6c-construction-safety.md) and its
[recovery checkpoint](ownership-implementation/m6c/recovery.md) preserve
the investigation and unfinished candidate patches separately from these
implementation checkpoints.

## Atomic RMW word and result projections

`AtomicRmwInst::values` relates the supplied word to the old value returned
by the same instruction. Its typed branches retain exact scalar integer,
scalar pointer, scalar floating and fixed floating vector shapes at the
classifying view's capability. The observer and verifier share the
operation-dependent category rules. Unverified instructions can expose an
ineligible pair at its shared exact type. Access size and alignment still
have their own LLVM requirements. The memory analysis uses `access_type`
directly. Typed RMW construction remains a separate admission path to finish.

The `crates` tree `cd7bbe1f2af45a9a2c138528f84b0a984cf89c83` passed
the Rust 1.96.0 `llvmkit-ir` unit tests, `builder_atomic`,
`atomic_rmw_projections`, `instruction_memory`, `parser_remaining_opcodes`,
`upstream_registry_drift`, the `AtomicRmwValuePair` compile-fail doctest and
the `typestate_compile_fail` harness. LLVM 22.1.4 verified llvmkit's
emitted RMW fixture and its use lists. Bitcode matched under `llvm-diff`.
LLVM's `test/Assembler/invalid-atomicrmw-scalable.ll` kept its original
FileCheck assertions for each split fixture.
Workspace Clippy passed with all targets, all features and `-D warnings`.

## Verified memory extents and access addresses

Verified memory queries preserve sizedness for load, store, compare-exchange
and RMW. Byte extents use the accessed type rather than the address's pointer
width or the allocation stride. `va_arg` retains its unknown forward extent.
The alias evaluator walks linked instructions in its verified function and
keys memory locations by pointer and exact access type. Arbitrary instruction
admission checks ownership, liveness and membership in the linked block and
function before granting the same evidence.

`VerifiedRead::load_address` and `store_address` require a classified handle.
They project and retain the instruction's exact physical access schema and
address space on the resulting address ID. Parsing supplies physical LLVM
types. A separate declaration supplies any nominal interpretation.

The `crates` tree `90f951c3f1f9d017b8ac183e14827cae6f5432d7` passed
the Rust 1.96.0 `instruction_memory`, `memory_ssa`, `memory_location`
and `upstream_registry_drift` integration targets and the
`memory_read_compile_fail` compiler suite. The memory checks cover
pointer-valued loads, mixed-address-space atomics, scalable extents and
live detached stores. LLVM 22.1.4 verified llvmkit's emitted fixture
and use lists. Bitcode matched native LLVM under `llvm-diff`. Workspace
Clippy passed with all targets, all features and `-D warnings`.

## External primitive field literals

External `IrField` declarations can select a supported primitive layout
and convert a host value to `FieldLiteral<T>`. The literal contains host
data. llvmkit materializes the physical constant in the current owner and
preserves the declared schema through the protected value, typed ID and
scope-preserving resolution. The result can feed a compatible store.
Widening retains the nominal declaration. Explicit erasure can remove it
while retaining the physical type.

Standalone materialization creates no instruction or constant-user edges
and consumes no body revision. It can return `MutationInterrupted`.
Direct stores check publication before interning the literal. Their
remaining publication effects still use `PublicationError`. Other layout
kinds use their separate value construction paths.

The `crates` tree `23504c21d8f5644e4a38193e25f9f4e7c55ddabb` passed
the Rust 1.96.0 `llvmkit-ir` unit tests, `builder_typed_memory`,
`dynamic_pointer_value`, `upstream_registry_drift` and `typestate_compile_fail`.
The focused checks cover revision exhaustion, a caught unwind during the
writer loan, cross-owner ID refusal, nominal erasure and proof escape.
LLVM 22.1.4 verified llvmkit's emitted external-schema example and use lists.
Workspace Clippy passed with all targets, all features and `-D warnings`.

## Compare-exchange operands and results

Classified compare-exchange exposes the address and the comparison and
replacement roles. The two values retain their shared exact LLVM type.
The pair classifies as scalar integer, scalar pointer or an ineligible
pair observed before verification. The access type is independent of the
address operand's pointer type. `result` returns the aggregate SSA value.
`extract_cmpxchg_success` and `extract_cmpxchg_old` explicitly emit or
fold unnamed extracts. The success field has an `i1` ID and the old field
retains its physical access type. A pointer-valued old result retains its
address space with no additional schema for accesses through that pointer.

On Rust 1.96.0 the `crates` tree
`79ee2488c4c8fd4425337249a03324432eac0c6f` passed
`cmpxchg_projections`, `builder_atomic`, `upstream_registry_drift`,
`instruction_memory`, `parser_function_body`, and `parser_remaining_opcodes`,
the `CmpXchgOperandPair` compile-fail doctest and workspace Clippy with all
targets, all features and `-D warnings`. LLVM 22.1.4 verified llvmkit's
emitted mixed-address-space compare-exchange, both extracts and its use
lists. Operation-specific RMW value contracts remain open.

## Verified integer operands at a protected edit point

`operands_target` keeps the classified integer shape in an owned match.
`FnPatch::with_integer_operands` admits its current identity, placement,
function membership and dependencies, then borrows the insertion point
immediately before the matched instruction. The handler receives both
current operands with their exact same-type relation and point availability.
The verified use establishes dominance at this anchor. Arbitrary IDs still
need availability admission, and results with edge or EH placement rules
require a separate contract. The callback can return IDs and must release
its position proofs. Edits that drop verification require a fresh pass read
before another loan.

The `crates` tree `5786fbc3a671ae154d7d682f94aa59a186a84fb1` passed
the Rust 1.96.0 `verified_integer_operands`, `builder_positioning_and_unary`,
`ownership_feasibility` and `upstream_registry_drift` integration targets
and the `with_integer_operands` proof-escape doctest. The integration tests
cover checked refusals after current verification expires, dependency and
operand changes, identity retirement, foreign owners and functions, and
`invoke` and `callbr` results. They also cover i37, scalable operands and
separate unreachable blocks. LLVM 22.1.4 verified llvmkit's emitted
unreachable-use transformation and its use lists. Workspace Clippy passed
with all targets, all features and `-D warnings`.

## Floating binary operations and negation

Classified floating binary operations and `fneg` preserve the float
format and the exact fixed or scalable vector count through operands,
results and typed IDs. The sealed `FloatingBinary` capability relates
both inputs to the result. `FnegInst` exposes its single operand.
Fast-math flags belong to both families. Integer no-wrap flags remain
available through the integer capability. Comparison results retain
their separate integer mask shape. Unnamed scalar emission receipts
preserve the distinction between an inserted instruction and a reused
value from the ordinary folder.

The `crates` tree `5a0cea8cd97f0610da5e33bb29dfd33a403d6c7e` passed
the Rust 1.96.0 `builder_fmf_and_phi`, `builder_wrap_flags`,
`semantic_integer_instructions`, `semantic_floating_instructions`,
`comparison_shapes`, `parser_function_body` and `upstream_registry_drift`
integration targets. The `FaddInst` compile-fail doctest and the
`typestate_compile_fail` harness passed. LLVM 22.1.4 verified llvmkit's
fixed and scalable floating arithmetic and negation, matching the native
assembly under `llvm-diff` and passing `verify-uselistorder`.
Workspace Clippy passed with all targets and `-D warnings` with the
workspace's default features.

## Classified GEP indexing and checked index edits

`GepInst::indexed_element_type` observes the current structural path.
Builders and the verifier share a private memo of successful indexing.
The common rewrite invalidates it before changing a noninitial index.
The checked editor admits a replacement index and retains the new
projection at publication. An invalid replacement preserves the
previous operands and type. Editing the base still requires a different
contract.

A schema-bearing address ID retains its declared access interpretation.
The classified instruction reports the currently selected element
type, which can differ after an edit. Operation eligibility remains a
separate check. The memo adds eight bytes to the GEP payload on x86-64.
The sizes of the containing instruction and value records stay at
184 and 320 bytes in the measured build.

The `crates` tree `d5213c7a6c9b50e89f9526a7049e85c37cdb1dde` passed
387 unit tests, 38 focused IR tests, seven provenance checks and 118
parser, cloning and analysis tests on Rust 1.96.0. LLVM 22.1.4
verified llvmkit's edited field selection and use lists. Native LLVM
also rejected the out-of-range field. Workspace Clippy passed for
all targets and features with `-D warnings`. An infallible path
projection would additionally require verified-body membership.

## Memory instruction alignment limit

Explicit alignment on allocation, load, store, RMW and compare-exchange
is admitted against LLVM's inclusive `2^32`-byte limit before
publication. The typed load builder checks it before registering an
implicit schema. The general `Align` type retains its existing range
for uses outside memory instructions.

The `crates` tree `13a10196e8cca4a7a850c972c5a716817948a488` passed
25 focused IR tests, 75 parser tests and seven provenance checks on
Rust 1.96.0. LLVM 22.1.4 verified llvmkit's emitted maximum-alignment
examples and use lists for all five instruction families, and rejected
`2^33`-byte alignment in their native textual forms. Workspace
Clippy passed for all targets and features with `-D warnings`.

## Load, store and RMW ordering domains

`AtomicLoadOrdering`, `AtomicStoreOrdering` and `AtomicRmwOrdering`
preserve applicable orderings from admission through construction,
storage and classified observations. A non-atomic load or store
carries no ordering. The parser retains LLVM's error precedence and
reports unordered RMW at the metadata token when an attachment
follows. Type, alignment and scope remain independent conditions.
MemorySSA uses the classified ordering predicates, including the
distinction between unordered and non-atomic accesses.

The `crates` tree `706e8a229251d4cd865fc4eb211d668031c42f3c` passed
387 unit tests, 110 focused IR tests, 127 parser and analysis tests,
four compile-fail doctests, four downstream compiler suites and seven
provenance checks on Rust 1.96.0. The `posix_race_scan` tree
`1f6b868bf5465808fab3d1a35b696e8a5d0262a8` passed nine tests.
LLVM 22.1.4 verified llvmkit's round-trip of all thirteen legal load,
store and RMW ordering combinations and their use lists. Bitcode
matched native LLVM under `llvm-diff`. Workspace Clippy passed for
all targets and features with `-D warnings`.

The optional load and store ordering fields and the RMW ordering
field each occupy one byte on x86-64.

## Vector GEP physical access schemas

`gep_access_with_indices` carries the selected physical LLVM type
through folding, emission and owner/liveness admission. A vector
address also retains its address space and exact fixed or scalable
count. It supports explicit schema erasure and has no ordinary scalar
load or store capability. The new route checks lane agreement and
source eligibility. Raw scalar and classified builders share its
indexing step and retain their existing construction boundaries.
Parsed access-schema observations and the complete transient proof
through the constant-expression folder remain open.

The `crates` tree `5b79f6fe02d0a20b0e85ae91722581db56c126f4` passed
48 focused IR tests, 144 parser tests and the compile-fail scalar
load/store doctest on Rust 1.96.0. LLVM 22.1.4 verified llvmkit's
fixed and scalable i37 indexing paths in address space 5 and their
use lists. Workspace Clippy passed for all targets and features with
`-D warnings`.

On x86-64, a raw dynamic pointer vector view and ID occupy 24 and 16
bytes. The schema-bearing forms occupy 32 and 24 bytes. The general
scalar-or-vector access view and ID occupy 56 and 48 bytes.

## Integer division, remainder, shifts and bitwise operators

The remaining integer binary instructions resolve to concrete scalar or
vector handles in the existing exhaustive classification. The shape and
exact operand/result relationship survive typed ID resolution. The
sealed integer capability now accepts the whole family. Only division
and right shifts expose `exact`, left shift shares the arithmetic
no-wrap capability, and `or` exposes `disjoint` separately. Result
receipts for unnamed scalar construction reuse the normal folder and
preserve the distinction between insertion and a reused value.

The `crates` tree `7bc807b9b8081d4d5342430a9c47a406440da63e` passed
68 focused IR tests, 78 parser tests and the compile-fail remainder
doctest on Rust 1.96.0. LLVM 22.1.4 verified llvmkit's scalable i37
fixture and use lists. Bitcode matched native LLVM under `llvm-diff`.
All four downstream compiler suites, the seven provenance checks and
workspace Clippy with all targets, all features and `-D warnings`
passed. The downstream rejection of a floating instruction remains
the same. Its diagnostic now lists the expanded integer implementors.

## Scoped exact dynamic integer pairs

`admit_integer_pair` compares the exact type slots of two integers whose
availability is already established in the same scope. The comparison
refuses an i37 and an i64 before publication. `int_add_pair` accepts
that pair and relates the original left operand to the immediately
available sum. Subsequent additions consume the resulting relation
without another width comparison. Extracting a persistent ID drops the
pair and point evidence.

`PublicationError` still reports interference from an assembly reader,
interruption or body revision exhaustion. The ordinary folder can
publish a symbolic constant user independently of the body counter.
The exhaustion regression asserts its reverse-use edge and its change
to the constant-domain revision. The caught-unwind test exercises both
body and folded retry paths through the same writer.

The `crates` tree `91ab1f37cbe0a6aefe77acef0f8482db4be86fa6` passed
386 unit tests, 26 focused integration tests and a private-pair
compile-fail doctest on Rust 1.96.0. LLVM 22.1.4 verified llvmkit's
two derived i37 additions and their use lists. Workspace Clippy passed
for all targets and features with `-D warnings`.

## Classified integer multiplication

`MulInst<S>` uses the same shape projection and sealed `IntegerBinary`
contract as addition and subtraction. It retains LLVM's no-wrap flags
and exact scalar, fixed-vector or scalable-vector type. A `MulId<S, B>`
resolves directly to the typed instruction after owner and liveness
admission. `int_mul_outcome` preserves the distinction between an
immediate instruction and a normally folded value.

The `crates` tree `ed0014a2c422f60b877cb9fcfc671f7a25ed344e` passed
10 focused IR tests, four parser tests, and a compile-fail doctest for
passing an add to a multiply-only consumer on Rust 1.96.0. Workspace
Clippy passed for all targets and features with `-D warnings`. LLVM
22.1.4 verified both i37 vector shapes and their use lists. Bitcode from
llvmkit's round-trip matched native LLVM under `llvm-diff`.

## Shared struct GEP index rules

The constant constructor, instruction indexing and stored-expression
verifier share the struct index step. A field takes a scalar i32 or a
fixed vector i32 splat. The constant constructor validates the original
index before canonicalizing a splat to its scalar field. A wider or
scalable field is refused before a zero-path fold or use registration.
The constant-expression parser now delegates the path walk and retains
LLVM's error and expression-start location.

The `crates` tree `5406e55010f99d774d4df9bc29aab0bcd1120980` passed
40 focused IR and 144 parser tests on Rust 1.96.0. LLVM 22.1.4 verified
llvmkit's round-trips of the full `Assembler/getelementptr.ll` and
`Assembler/opaque-ptr.ll` fixtures, including use lists. Native LLVM
also reproduced the scalar and vector i64 field diagnostics. The
operation's source, result lanes and semantic flags retain their
separate admission boundaries. Workspace Clippy passed for all targets
and features with `-D warnings`.

## Function builder attribute flags

`ReturnAttributeFlag` and `ParameterAttributeFlag` select payload-free
flags at the correct attachment site. Statically selected flags require
no admission. Dynamic `AttrKind` conversion distinguishes missing payloads
from an invalid site. A bare `captures` requires a payload. Both typed and
raw builder attachments admit parameter indices against the fixed
signature before publication.

Type-specific conditions, attachment conflicts and the general raw
attribute editor remain in M6. A legal attachment can express a semantic
promise whose fulfillment is separate from IR structure.

The `crates` tree `45a5f8cc84e44a4208876a087c79ef7173ab3af7` passed
54 focused IR tests, five attribute unit tests, 145 parser tests, two
compile-fail doctests, and four downstream compiler suites on Rust
1.96.0. Workspace Clippy passed for all targets and features with
`-D warnings`. LLVM 22.1.4 verified llvmkit's `noundef` attachments and use lists.
Native LLVM refused bare `captures` and a return-slot `noinline`.

## Exact physical result of scalar indexing

`gep_dynamic_access` accepts a raw scalar pointer and an explicit LLVM
source type. It keeps the indexed type and address space in the result ID
through folding, emission and owner/liveness admission. A schema-bearing
input must deliberately project its raw pointer. The result carries the
physical indexing interpretation independently of any nominal schema
on the original address.

The ordinary scalar GEP builder and this projection share one transient
indexing result. The projected path admits source and access eligibility
before the folder can reuse a value. The ordinary raw path still supports
incomplete IR. Shared constant-expression and vector schema admission
remain in M6.

The `crates` tree `77af240f44529b1d5844445ff7bc81ebe4fee779` passed
114 focused IR tests and 70 constant parser tests on Rust 1.96.0.
LLVM 22.1.4 verified llvmkit's nested scalar GEP and use lists in address
space 5. The original `Assembler/getelementptr.ll` round-trip and
use-list checks passed.
All four downstream compiler suites and workspace Clippy with all
targets, all features and `-D warnings` passed.

## Unnamed protected addition

The [Record loop](ownership-implementation/record-protected.rs) uses
`emit.int_add(old, 4i64)`. The operand seal carries exact static integer
width and point availability from a load. An immediate insertion
reserves its body publication before interning either literal. The
default folder shares scalar integer folding with the ordinary builder,
including symbolic expressions and nested reassociation. `NoFolder`
still emits a literal pair.

The two-argument method returns `PublicationError`. A caught
interruption or active assembly reader can refuse either arm.
Only instruction insertion can exhaust the body revision.
Folding can publish a constant user and its reverse uses in the
constant domain after body revisions are exhausted. The exhaustion
regression exercises both effects in the same writer. Named and custom
folder operations retain the checked `int_add_with_flags` path.

The `crates` tree `17de737eadd1ee02c22b08abd24282b54c12add6` passed
169 focused IR tests, 92 parser and pass tests, the publication and
caught-unwind tests, and all four downstream compiler suites on Rust
1.96.0. LLVM 22.1.4 assembled and verified the four Record loop
outputs and the reassociated symbolic addition, including use lists.
Each Record output matched the ordinary typed builder byte for byte.
Workspace Clippy passed for all targets and features with `-D warnings`.

## Fence and compare-exchange ordering domains

`FenceOrdering`, `CmpXchgSuccessOrdering` and
`CmpXchgFailureOrdering` carry the legal LLVM ordering domains through
construction, storage and observation. The parser admits independently
supplied ordering tokens once and retains their diagnostics. The
verifier keeps the independent operand and access-size checks.
Compare-exchange accepts monotonic success with sequentially consistent
failure, as LLVM 22.1.4 does.

The `crates` tree `4146fffb5165480d0ce55cba926a9a2fedcaa1eb` passed
68 focused IR tests, 101 parser tests and two compile-fail doctests on
Rust 1.96.0. LLVM 22.1.4 verified llvmkit's emitted fences,
compare-exchange and use lists. Native LLVM also rejected unordered
and monotonic fences and release and acquire-release failure orders.
Load, store and RMW ordering domains and typed compare-exchange result
projections remain in M6.

All four downstream compiler suites passed on this tree. Workspace
Clippy passed for all targets and features with `-D warnings`.

## Typed block parameter coverage

Typed blocks use the same tuple definitions as typed function
signatures, through sixteen parameters. A schema marker's formatting
and copying implementations do not limit block typing. Block handles
and persistent IDs retain the invariant parameter marker. The dynamic
block API still supports parameter lists discovered at runtime.

The `crates` tree `370016a6ca64f8a694a8e5a7633610b5647cac0f` passed
56 block, call, SSA and signature integration tests, three marker
tests, and the four downstream compiler suites on Rust 1.96.0.
LLVM 22.1.4 verified llvmkit's sixteen-parameter output and use lists.
The example includes a non-`Copy` derived schema and retains its exact
type through branch construction and verified ID resolution.
Workspace Clippy passed for all targets and features with `-D warnings`.

## Classified allocations and exact dynamic sequential addressing

`AllocaInst` exposes its optional scalar integer count with the exact
runtime width and its scalar pointer result with the allocation's
address space. `AllocaInstId` resolves directly to the classified
allocation after owner and liveness admission. A parsed allocation can
still describe an opaque type before verification. Its allocated type
does not establish memory eligibility.

`element_gep_dynamic_access` steps through elements of the selected
dynamic schema, so its physical type and any nominal key survive both
emission and folding. The base address space survives ID resolution.
The builder checks dynamic source eligibility before publication,
including the distinct rules for scalable vectors and scalable structs.
It cannot derive a new nominal schema by inspecting an LLVM struct body.

The `crates` tree `c06d03efafc559ba683f30583b823649181c663e` passed
58 focused IR tests, 163 parser tests and the allocation-ID compile-fail
doctest on Rust 1.96.0. All four downstream compiler suites passed.
LLVM 22.1.4 verified llvmkit's `i37` allocation and emitted GEPs in
address space 5 and their use lists. The original scalable-struct GEP
negative FileCheck run passed.
Workspace Clippy passed for all targets and features with `-D warnings`.

## Protected literal stores and Record arithmetic

A protected store accepts a built-in layout-compatible literal, a
same-scope schema-bearing value, or a same-scope canonical static integer
value whose width matches the field. The store's seal excludes caller
conversions. A refusal of the publication guard precedes literal
interning.

A protected load of a canonical static integer supplies arithmetic's
width and point evidence. The result can feed a compatible store directly.
The [runnable Record loop](ownership-implementation/record-protected.rs)
uses the default folder and publishes each non-folded instruction as it is
built. Only its final value ID leaves the writer. It resolves that ID once
for the return outside the protected scope.

```sh
cargo +1.96.0 build --locked -p llvmkit-ir --lib
target=${CARGO_TARGET_DIR:-target}
rustc +1.96.0 --edition=2024 -L "dependency=$target/debug/deps" \
  --extern "llvmkit_ir=$target/debug/libllvmkit_ir.rlib" \
  docs/design/ownership-implementation/record-protected.rs -o /tmp/llvmkit-record
/tmp/llvmkit-record 3
```

This checkpoint used the checked arithmetic path with an empty name.
The [unnamed addition checkpoint](#unnamed-protected-addition) supplies
the current method and preserves the checked path for named and custom
folder calls.

The `crates` tree `ea04435d24671a3b8d35a383b4b8c64eadb9979d` passed
24 focused integration tests, the literal-store exhaustion test, seven
interruption tests and all four downstream compiler suites on Rust
1.96.0. Workspace Clippy passed for all targets and features with
`-D warnings`. With loop lengths 0, 1, 3 and 8, the protected and
ordinary typed builders printed identical IR. LLVM 22.1.4 passed
assembly, verification and use-list checks on each output.

## Protected stack field projection

`alloca(schema)` returns a `StackAddress`. A generated field selector
projects that address within the writer, keeping the field schema, pointer
address space, ABI alignment and point availability. The result can feed
loads, stores or another stack field projection. The sealed
`ProtectedAddress` capability admits both protected address forms through
these operations without invoking downstream conversions.

```rust,ignore
let schema = emit.admit_alloca::<Record>()?;
let record = emit.alloca(schema)?;
let offset = emit.field_gep(record, RecordFields::OFFSET)?;
let literal = ir.i64_type().const_int(0i64);
let initial = emit.resolve(offset.id())?.interpret_value(literal.as_erased())?;
emit.store(emit.available_value(initial.id())?, offset)?;
let old = emit.load(offset)?;
emit.store(old, offset)?;
```

The [implementation test](../../crates/llvmkit-ir/tests/builder_typed_memory.rs)
exercises a runtime loop. Each unnamed emission
can return `PublicationError` for interruption, an active assembly reader
or an exhausted revision. The stack base proves this GEP cannot fold with
either built-in folder. Its index literals are interned after publication
has been admitted. Selection remains independently total. The GEP uses
empty no-wrap flags.

An independent address admitted for load/store does not establish
stack-derived provenance. Its GEP can still need source eligibility and
constant folding. The next Record slice wires protected operands and
folding through arithmetic and literal stores.

The `crates` tree `db4589d7341b0da0ea311a76e556a19602012945` passed
23 focused integration tests, the two stack revision tests, seven
interruption tests and the four downstream compiler suites on Rust 1.96.0.
Workspace Clippy passed for all targets and features with `-D warnings`.
The protected Record loop printed the same IR as the preceding checkpoint
and passed LLVM 22.1.4 assembly, verification and use-list checks.

## Classified GEP operands and result identities

`GepInst` exposes its base, indexing path and result as scalar or vector
projections. Vector operands retain the exact lane count and scalability.
The result retains the pointer address space and cannot be passed to an
ordinary load as a scalar address. `gep_with_indices` accepts admitted
operand categories and returns a `GepPointerId`. Resolving it retains the
scalar or vector variant at the observer's capability. LLVM pointer shape
does not identify a nominal access schema.

The instruction parser keeps LLVM's diagnostic order and uses the
builder's index-path walk. The public indexing query admits the owner and
liveness of its supplied indices before reading their slots. The ordinary
folder still reuses a zero-offset base with its original identity.

The `crates` tree `af2f7e3cce0e2716410b13970da36a29643aafca` passed
187 focused IR tests, 181 parser and downstream pass tests, and all four
downstream compiler suites on Rust 1.96.0. LLVM 22.1.4 verified llvmkit's
fixed and scalable vector GEPs and their use lists. The original
`Assembler/getelementptr.ll` and `Assembler/opaque-ptr.ll` round-trip
checks and use-list runs also passed. Workspace Clippy passed for all
targets with `-D warnings`.

Shared admission for constant-expression GEPs, schema propagation
through vector GEPs and protected field emission remain in M6.

## Atomic address and verifier admission

The raw cmpxchg and RMW builders take a scalar pointer or its typed ID.
The parser already admits that address at the instruction's operand
boundary. The verifier checks the opcode's scalar or fixed-vector operand
family and the value type's unrounded fixed bit size using the data
layout. The parser retains LLVM's separate rounded store-size check
and unsigned width projection. The existing ordering and text assertions
continue to run.

The `crates` tree `14caaddaac5a9d96fc989b4b26b7c3842c327e2a` passed
196 focused runtime tests, two scalar-address compile-fail doctests, and
the four downstream compiler suites on Rust 1.96.0. Workspace Clippy
passed with all targets, all features and `-D warnings`. LLVM 22.1.4
passed the original atomic instruction round-trip and use-list runs
and the original negative RMW FileCheck runs.

Operation-specific ordering types, typed atomic results and default
alignment parity remain in M6.

## Protected stack allocation

`admit_alloca::<T>()` registers the declared layout, checks stack
eligibility and records the allocation address space, preferred allocation
alignment and ABI access alignment. It refuses an interrupted owner or an
AMDGPU allocation space other than 5 before registration. A registration
can publish a type definition independently of any body instruction.

`alloca(schema)` publishes an unnamed allocation at the protected point
and returns its available schema-bearing address. The same layout witness
can be reused throughout that point. Each operation still guards its own
write and can return `PublicationError`. The revision-exhaustion test
allows a second allocation to reuse the writer's unobserved body revision
and refuses the next one after an analysis observation.

The `crates` tree `0665244c838b3d3c6f1d548ec04ec299d143e607` passed
39 focused runtime tests and all four downstream compiler suites.
LLVM 22.1.4 verified the Record loop with protected allocation and
its use-list order. Its emitted IR matched the preceding loop byte for
byte. The original AMDGPU alloca fixture passed its FileCheck run.
Workspace Clippy passed with all targets, all features and `-D warnings`.

## Protected unnamed loads and stores

A protected writer admits an address's live identity, exact access type,
availability and default alignment once. Loads publish immediately and
return an available schema-bearing value. Stores use its evidence directly.

```rust,ignore
let load_id = builder.with_position(|emit| {
    let address = emit.admit_memory_address(offset_id)?;
    let value = emit.load(address)?;
    for _ in 0..steps {
        emit.store(value, address)?;
    }
    Ok(value.id())
})?;
```

Each unnamed emission returns `PublicationError` for the real remaining
effects. A new edit revision may be unavailable, an earlier write may be
interrupted, or assembly printing can prevent mutation. First-write revision
accounting still arms a fresh interruption guard for each emission. Address
and value proofs stay inside the callback, while the returned ID retains
the schema for fresh owner and liveness admission.

Independent stored-value admission refuses `swifterror`, whose store
legality depends on the specific destination. The ordinary builder retains
LLVM's legal same-value address case. Protected admission currently covers
arguments, globals, constants and preceding local definitions. A definition
in another block still needs a dominance-backed admission path.

The `crates` tree `ecd2ece9dae0a57f56ac0531bbb6750eec6e2757` passed
24 focused runtime tests and all four compiler suites. The runtime
tests include a caught unwind during the protected store and refusal
to continue through the same writer. The compiler tests reject escape
of the protected address and its availability proof. LLVM 22.1.4
assembled and verified the protected Record loop and its use lists.
Workspace Clippy passed with all targets, all features and `-D warnings`.

## Memory verifier eligibility

The verifier enforces LLVM 22.1.4's scalar allocation count and scalar
load/store address requirements. A sized type can still be illegal for
stack allocation. The stack check walks arrays and structures when testing
for target extensions that lack the local property, and memoizes the
answer for defined struct bodies. The positive target extension vector
fixture still verifies as written.

The `crates` tree `b1e66353191ac334f512cffb2d25c8b23928716b` passed 57
focused parser, IR construction and verifier tests, and workspace Clippy
with all targets, all features and `-D warnings`. LLVM 22.1.4 passed the
original FileCheck runs for both negative alloca cases and the positive
target extension vector case. The negative inputs are byte-identical to
the upstream split files, including their trailing blank lines.

## Static access values

`typed_load` and the load builder's `typed` method return a
`StaticAccessValue`. Its ID preserves the declared schema, with
`AccessSchema::Id`, `SchemaAt::Observation`, and `ViewIn` describing the
same identity and observation capability. Typed stores accept the ID
or its resolved view and avoid rechecking the physical types. The store
still admits the owner and liveness of separately supplied values.
Built-in scalar fields accept the corresponding exact typed values
and literals. The store admission recognizes concrete operand families,
so a custom conversion alone does not establish a trusted store operand.

`interpret_value` selects the address's admitted declaration for a
separately supplied value after checking owner, liveness and exact LLVM
type. The [external schema example](../../crates/llvmkit-ir/tests/dynamic_pointer_value.rs)
uses this for a host-supplied distance, then resolves the loaded ID under
read-only capability and stores the result through the same declared
field. Static values can widen to dynamic values without losing the
nominal key. Explicit nominal erasure projects a crate-owned LLVM value
of the same physical layout. For aggregates that projection is a
`StructValue`, with no downstream wrapping step.

The `crates` tree `a60e1ece739e8b3713fa44029b5daa0d83554b55` passed
101 focused runtime tests and the downstream compiler checks on Rust
1.96.0. The access-schema compiler fixture rejects unrelated nominal
operands with the same physical layout and an external conversion over
a caller's own module brand. Workspace Clippy passed with all targets,
all features and `-D warnings`. The updated Record example emitted
identical LLVM IR to the preceding checkpoint and passed LLVM 22.1.4
verification and use-list checks.
On x86-64, a static schema value and its ID measure 24 and 16 bytes,
respectively, matching the underlying value and ID. Widening to the
dynamic nominal representation measures 48 and 40 bytes. These are
layout measurements. The paired performance comparison remains due.

## Schema-bearing scalar addresses

`PointerValue::with_pointee` yields a `PointeeAssertion`. It selects an
interpretation for a builder to admit and gives no schema-bearing ID. Typed
allocation and typed scalar GEP return `TypedPointerValue`, which retains the
exact layout with the declared schema. Its `TypedPointerValueId` resolves
through the underlying pointer ID for owner and liveness and then projects
the retained layout at the observing capability. The generic `ViewIn`
contract is for resolution. The places that can mint a PHI or the result of
an already-classified instruction keep their own sealed minting rules.

`FieldSelector<S, I>` is a total structural projection against the declared
field tuple. `#[derive(IrStruct)]` provides named selectors such as
`RecordFields::OFFSET`. Selection requires neither registration nor an IR
write. `field_gep` uses the admitted body and selector and emits plain GEP by
default. `field_gep_with_flags` accepts explicit promises. The sealed trusted
folders preserve the indexing relation before carrying the schema to a fold
result. Custom raw pointer folders use the general GEP builders and can
explicitly select a physical access type for the resulting pointer.

`DynamicPointerValue` retains exact LLVM type identity and an optional
nominal declaration. `widen_schema` on the static view or ID retains both.
Address-space erasure, nominal erasure and complete access-schema erasure
are separate. `for_access` on a raw scalar pointer checks owner, liveness and
the selected type's access-schema domain. It records a physical
interpretation, including when the pointer does not come from an allocation
of that type. Ordinary loads and stores check sizedness for default ABI
alignment. A dynamic load carries its selected interpretation through a
`DynamicAccessValueId`. Dynamic stores check owner, liveness, exact type and
nominal equality. Loading a pointer gives the pointer's own LLVM address
space without selecting another access schema for that pointer.

The [Record loop](../../crates/llvmkit-ir/tests/builder_typed_memory.rs)
uses ordinary unnamed construction and the normal folder. It retains a
field address ID through a host-side loop and checks immediate publication.
This checkpoint keeps the genuine admission, naming, and publication
errors on ordinary builders. The protected unnamed writer, operation
eligibility for the remaining forms, and vector schema GEPs are part of
the remaining M6 work.

### Scalar schema verification

The `crates` tree `deb03f9e7cae943336fca681b9511a238bd9da43` passed
154 focused runtime tests and all four downstream compiler suites on Rust
1.96.0. Workspace Clippy passed with all targets, all features and
`-D warnings`. Formatting and whitespace checks passed. Run the focused
checks with the pinned diagnostic configuration from the ownership handoff.

```sh
cargo +1.96.0 test --locked --all-features -p llvmkit-ir \
  --test address_space_pointers --test builder_gep --test builder_typed_memory \
  --test derived_struct_schema --test dynamic_pointer_value --test struct_schema \
  --test type_components --test upstream_registry_drift --test typestate_compile_fail
cargo +1.96.0 test --locked --all-features -p llvmkit-ir --lib module::signature_publication_tests
```

LLVM 22.1.4 assembled, verified and disassembled the three-iteration Record
example, including the plain and explicitly flagged GEPs. The instruction
text survived the round trip, and `verify-uselistorder` passed. The pinned
`Assembler/getelementptr.ll` fixture passed its original FileCheck
and use-list commands. The schema selector's plain GEP default is the
intentional emission policy described above.

Verification used the normal incremental build configuration. Superseded
generated cache directories were archived to recover disk space. The
paired performance and compilation-cost measurements remain due at the
M6 exit gate.

## Mandatory operand classification

**Subsequent D3 and D7 findings.** This section records the original
checkpoint. [Classified access](classified-instruction-operands.md) now
excludes universal erasure. The checks described here for demanded bits
apply to occurrences. Two value-based queries still bypass admission in
the [owner reproducer](ownership-implementation/m6c/erasure/identity.md).

Classify an instruction with `kind`, `terminator_kind`, or `classify`
before reading its operands. Use the concrete opcode handle for typed
roles. Generic consumers can walk `Classified::operand_occurrences` with
roles and PHI predecessors intact, then get `Use::operand_id` for a
heterogeneous worklist. Successors remain separate. The traversal snapshots
data operands without running caller code under a storage borrow.

```rust,ignore
let classified = instruction.classify();
for occurrence in classified.operand_occurrences()? {
    worklist.push(occurrence.operand_id());
}
```

`Classified::operand_target(role)` captures a fresh match for checked
replacement. A retained occurrence remains a historical observation. The
dominance tree checks the predecessor before mapping a PHI occurrence to
an edge. Demanded-bits queries check the analyzed module and function and
the current role and operand before consulting the result. Floating-point
sign queries identify the magnitude argument by its call role.

`User`, its numeric accessor methods and the unclassified editor selector
are removed. Downstream tests cover erased values, reverse-use snapshots,
attached instructions and non-terminators. The private walk continues to
serve observation, registration and replacement.

Integer and floating comparisons retain scalar or vector operands and
project an `i1` or matching boolean vector. Their typed IDs preserve that
relationship across resolution. Binary wrap and exact flags are restricted
to the concrete opcodes that support them. `BinaryOp::erased_operands`
retains exact runtime equality even after explicit marker erasure. Dynamic
floating arithmetic and comparisons reject distinct types before folding
or emission. The full rollout to the other instruction families,
schema-bearing pointers and admitted construction remains in M6.

### Checkpoint verification

With the checkpoint's `crates` tree `72603c602030ec1d9aba954f92c8b189af55cd09`,
the following command passed 348 runtime tests and four downstream compiler
test suites. Counts come from the sum of the runtime and compiler harness
`test result` lines. Workspace Clippy passed with `--all-targets
--all-features -- -D warnings` on the same tree. The final tree
`f36a9140f28e7b36ed42e643a143cee20f3033f3` also removes a redundant
intra-doc link target and passes `cargo +1.96.0 doc --workspace --no-deps
--all-features` with `RUSTDOCFLAGS=-D warnings`.

```bash
cargo +1.96.0 test --offline --locked --all-features --no-fail-fast --jobs 2 \
  -p llvmkit-ir -p llvmkit-asmparser -p llvmkit-transforms \
  --test assumptions --test capability_typestate --test cfg_edit_plan \
  --test checked_instruction_clone --test checked_operand_replacement \
  --test checked_phi_replacement --test comparison_shapes --test constant_fold_freeze \
  --test constant_folder_builder --test demanded_bits --test dominator_tree_basic \
  --test fp_predicate --test instruction_typed_operands --test known_fp_class \
  --test long_splat_folds --test memory_ssa --test phi_batch_insertion \
  --test snapshot_admission --test speculation --test ssa_repair --test typed_pass_handlers \
  --test typestate_compile_fail --test builder_wrap_flags --test semantic_integer_instructions \
  --test parser_use_list --test parser_modifiers --test ordinary_forward_folding \
  --test upstream_registry_drift --test dead_code_elimination --test matchers \
  --test folder_hook_dispatch --test boundary_door_drift
```

LLVM 22.1.4 verified the comparison fixture and llvmkit's printed result
with `llvm-as`, `opt -passes=verify` and `verify-uselistorder`. Canonical
`llvm-dis` output matched after filtering module and source-path headers.
LLVM passed the existing FileCheck directives for `Assembler/flags.ll`
and `Transforms/InstCombine/copysign.ll`.

Disk pressure required archiving superseded incremental generations under
`/dev/shm/m6-classification-cache` after verifying the archives. The active
incremental cache and performance evidence were preserved. Run the paired
performance protocol at the M6 exit gate.

## Classified integer add and sub

The M6 branch includes the validated M5 baseline through `8ea00b23`.
The first implementation slice establishes typed `AddInst` and `SubInst`
views through the existing `InstructionKind`. Scalar, fixed-vector and
scalable-vector operands retain their exact shape. The sealed
`IntegerBinary` capability exposes the same-type pair without narrowing
individual operands. The persistent `AddId` and `SubId` resolve at the
owner's capability, checking owner and liveness and projecting the common
payload without a second opcode refinement.

The ordinary `int_add_outcome` and `int_sub_outcome` methods use unnamed
emission and the existing folder. An inserted instruction carries a typed
opcode ID. A reused value carries its integer value ID. Static vector
builders admit ownership and liveness before folding, then use the exact
type their markers already establish. The dynamic builder retains its exact
runtime type admission.

The shared operand walk serves registration, lookup and replacement in the
same order. Occurrence roles preserve repeated uses and PHI predecessors.
The legacy operand API remained during this first slice. The succeeding
checkpoint covers its removal. Role-local availability, broader instruction
families, and the full [M6 exit gate](ownership-implementation.md#evidence-required-at-each-exit)
remain in scope. M7 follows the verified M6 exit.

The dimensional API now exposes `BitSize` and `ByteSize`. Its compiler
fixtures check that a bit count cannot be passed as a memory extent and
that fixed and scalable quantities have no total ordering. Shape admission
also seals static vector elements and brands independently from array
element declarations. The downstream compiler fixtures pin these boundaries.

### Add and sub verification

The focused runtime suite tested the `crates` tree
`dc01e62be49206a7720cec2c6a2d25972a328e2c` in this checkpoint.
The focused Rust 1.96.0 run covered 288 tests across 19 `llvmkit-ir` and
`llvmkit-asmparser` integration targets. The `typestate_compile_fail` harness
passed all four suites. Its fixtures reject other opcodes in an add-only
function, reject floating operations under `IntegerBinary`, and rule out
forged static layout and PHI projections. The generic runtime test resolves
an integer operand through its shape's ID in both scalar and vector cases.
Workspace Clippy with all targets, all features and `-D warnings`, the
`vec_len` compile-fail doctest, and formatting checks passed.

Run the new downstream examples with
`cargo +1.96.0 test --locked --all-features -p llvmkit-ir -p llvmkit-asmparser --test semantic_integer_instructions`.

LLVM 22.1.4 passed the original `llvm-as` to `llvm-dis` and FileCheck
checks for the add and sub flag fixtures. The scalable `i37` input passed
LLVM verification and use-list round trips. The ports keep the upstream
assertions and run the Rust-specific semantic checks separately.

The local 64-bit layout check measured `AddId<i32, DynBrand>` and the
corresponding integer value ID at 16 bytes each, the `AddInst` view at
32 bytes, and the same-type operand pair at 48 bytes. The fixed-role getter
reads the stored payload and uses the admitted result type without allocating
or refining the opcode. These checks cover projections. The paired M6
performance comparison, including the M5 MemorySSA workloads and open
metadata-only compilation slowdown, is still due at the M6 exit gate.

## Original archived snapshot

The first commit on this branch archived the unfinished work from stash
`725bc451c2b492c3ba714921559b4df8932886d4` on its original parent
`7e47f124f0c2a63b981ac4dcde1bda56cafb2196`. The 17 tracked paths and
one previously untracked compile-fail fixture are preserved verbatim.
The [validated baseline](https://github.com/r3bb1t/llvmkit/tree/8ea00b239e8919b1f6a466d09202e481748fab73)
contains the later quality repairs and approved design.

### Status at archival

- The role-aware operand walker in `instruction.rs` and `use.rs` still needs
  caller wiring, classified projections, typed opcode IDs, and removal of
  unrestricted public operand routes.
- The dimensional quantities draft changes layout, folding and memory
  extent callers. Downstream tests refer to root-level `BitSize` and
  `ByteSize` exports that are absent in the snapshot. The new
  `bit_size_is_not_a_byte_extent.rs` fixture also needs trybuild registration,
  an expected diagnostic and a provenance entry.
- The original parent recorded 11 inherited workspace test failures and
  11 unsupported strict optimizer runs. These are historical parent
  results. The [post-M5 handoff](https://github.com/r3bb1t/llvmkit/blob/8ea00b239e8919b1f6a466d09202e481748fab73/docs/design/ownership-implementation/handoff.md)
  records the separate repairs, measurements and remaining optimizer gaps.

Verification for this archival commit is limited to Git content and branch
identity. The M6 snapshot's build and test status is unverified. Separate
scratch follow-ups described in the handoff are outside this stash.
