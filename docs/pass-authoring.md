# Pass and analysis guide

Write a pass as an ordinary synchronous Rust function or closure. Its
parameters name the IR views and analysis results it needs. The adapter
prepares the requested analyses and lends their results for that read.

## Read a function and its analyses

```rust
use llvmkit::asmparser::parse_dynamic;
use llvmkit::ir::{
    AAResults, Analyses, DynBrand, FunctionView, IrResult, inspect_function, run_function_pass,
};

fn report_memory<'read>(
    function: FunctionView<'read, DynBrand>,
    alias: AAResults<'read, DynBrand>,
) -> IrResult<()> {
    for block in function.basic_blocks()? {
        for instruction in block.instructions()? {
            let access = alias.memory_instruction(instruction)?;
            println!("{:?}: {:?}", instruction.opcode(), alias.mod_ref(&access)?);
        }
    }
    Ok(())
}

fn main() -> IrResult<()> {
    let source = "define i32 @read(ptr %p) { %v = load i32, ptr %p ret i32 %v }";
    let module = parse_dynamic(source).expect("sample parses").verify()?;
    let function = module.function::<i32>("read")?.expect("sample defines @read");
    let mut analyses = Analyses::new();
    run_function_pass(inspect_function(report_memory), module, function, &mut analyses)?;
    Ok(())
}
```

Pass a storable function ID to `run_function_pass` when you move a verified
module into the driver. The `FunctionView` and `AAResults` borrows are scoped
to the handler. The driver prepares built-in function inputs such as
`AAResults` and `Dominators`.
Register module inputs such as `CallGraphAnalysis` and
`GlobalsModRefAnalysis` with `Analyses::register_module_analysis` before
requesting their typed views. For a build-and-run example that also edits
the IR, see [the authored pass example](../llvmkit/examples/authored_pass/README.md).

## Configure and query analyses

Register providers through `Analyses::register_function_analysis`,
`register_cfg_analysis` or `register_module_analysis`. Replacing a provider
expires cached results at both levels in that bundle. Other bundles keep
their own configuration and cached results. Use `function_result` or
`module_result` to request results outside a pass. The shared manager
accessors support cache inspection.

For a standalone function query, pass an IR read and a saved function ID.
Use `module.analysis_read()` on a verified owner or
`layout.analysis_read()` during unverified construction. The layout read
borrows the token for as long as the result is in use, so an attachment
edit takes place after the read ends. Copy out the facts needed after an
edit and treat them as historical. Acquire a new result to observe the edit.

```rust,ignore
let tree = analyses.function_result::<DominatorTreeAnalysis, _>(
    module.analysis_read(),
    function,
)?;
```

A provider receives `FunctionAnalysisQueries` or `ModuleAnalysisQueries`
for the subject being analyzed. Use `queries.result::<Dependency>()?` to
compute a dependency on demand, or `queries.cached_result::<Dependency>()`
to inspect a result that is already available. These borrows use the
driver's instrumentation. A provider cannot change the active configuration.
A request for an unfinished result on its own dependency path returns
`IrError::AnalysisDependencyCycle`.

For a typed function input, implement `PrefetchableAnalysis`. Its default
requires explicit registration. A provider that can supply its own default
can implement `register_default` and call `vacancy.insert(Self::default())`.
Use `vacancy.insert_cfg` for a result that implements `CfgIncremental`.
The driver offers the vacancy only when that provider is missing.

## Choose an adapter

| What the pass needs to do | Adapter |
|---|---|
| Read a function or module | `inspect_function`, `inspect_module` |
| Select functions in a read-only module pass and request their analyses | `inspect_module_with_functions`, then `ModulePhases::read_function` |
| Inspect, then edit instructions, CFG, or module | `inspect_then_patch`, `inspect_then_reshape`, `inspect_then_rewrite` |
| Alternate reads and edits | `iterative_patch`, `iterative_function`, `iterative_module` |

Two-phase handlers return an optional owned edit plan. Use branded IDs in
the plan and resolve them inside the editor as needed. Iterative handlers
use `read` and `edit` on the same phase object. The borrow checker prevents
live analysis views from crossing into an editor.

Use `FunctionPass::run` for the direct counterpart to LLVM's
`run(Function &, FunctionAnalysisManager &)`. The
[checked transformations example project](../crates/llvmkit-ir/examples/checked-transforms/README.md)
shows passes written this way. The iterative adapters are for a pass that
needs to read analyses again after editing. Traverse instructions and blocks
with their ordinary Rust iterators.

| Capability | What it permits |
|---|---|
| `Inspect` | Read a function or module |
| `PatchBody` | Change instructions inside existing blocks |
| `ReshapeCfg` | Change blocks, terminators, and CFG edges |
| `RewriteModule` | Change module contents, including globals and functions |

The driver derives preservation from the capability and observed edits. A
body edit can preserve CFG analyses. CFG edits can preserve an analysis
when the driver observes its repair. The returned module's verification
state follows the pass capability. A read-only pipeline returns
`Module<B, Verified>`. A mutating pipeline returns
`Module<B, Unverified>`, which needs `verify()` before another
verified-only driver call. See [the type-safety guarantees](type-safety-vs-llvm.md#11-passes-cannot-lie-about-what-they-preserve).

### Edit a branch or PHI

Use `FnReshape::apply_cfg_edit` when a change spans blocks. Each call to
`CfgEditPlan::reserve_block` returns a reservation. Save its `id()` for edges
to the new block, then pass the reservation to `terminate_block` exactly once.
The ID lets the plan describe loops before allocating blocks. Obtain the old
terminator with `instruction.replaceable_terminator()` before recording a
replacement. Supply values for each existing destination's PHIs
in instruction order. Use the same value on parallel edges.
`CfgEditResult::block` resolves a planned block ID after a successful edit.

If the decision also depends on a computation, retain its owned match
with `plan.depending_on(target)`. For decisions made from verified
analysis results, use `plan.with_analysis(read)?` before leaving the read
phase. Each call adds a premise. Application checks all of them before the
first write, including module identity for a dynamic brand. A changed premise
can return `CfgPlanError::StalePremise`. An erased dependency can fail
identity admission first with `ErasedValueId`. A changed terminator or a change to
its transferred debug records expires the replacement itself. Recompute
the decision after either refusal. A fresh ID alone cannot restore it.

The editor validates the projected graph and its ordinary SSA operands
before publishing changes. It records edge changes for analysis repair.
`remove_dead_block` accepts a block whose remaining references are confined
to the removal set or eliminated by the edit. The editor rejects new edges
into the entry block, surviving references such as `blockaddress`, and PHIs that
would lose their last incoming. EH and metadata changes that require
specialized repair use separate editing paths.

A typed terminator editor exclusively borrows the CFG editor. Obtain the
IDs and constants you need before taking the loan. You can apply several
edits through one mutable handle. Collapsing a conditional branch consumes
the handle. Finish using it before inspecting or editing through the parent.

The typed terminator editors split an edge by adding a forwarding block
and moving that occurrence's PHI predecessor entries. Use
`edit_br(block)?.split(name)` or `edit_cond_br(block)?.split_then(name)` and
`split_else(name)` for a branch. For a switch, use
`edit_switch(block)?.split_default(name)` or `split_case(constant, name)`
with a `ConstantIntValue`. Each split returns the placed forwarding branch.
Pass that anchor to `builder_before` to insert on the new edge, or call
`block()` for the forwarding block's persistent ID.
`FnReshape::replace_with_branch` installs a direct or conditional branch
with the same successor multiset as the existing branch or switch. Both
work on parsed IR. The replacement accepts an `i1` condition and checks its
availability at the terminator. Terminators with loop metadata require a
metadata-aware split. Branch replacement accepts debug locations and
refuses other attachments that may depend on the opcode or edge order.

Use `edit_invoke(block)?.split_normal(name)` to insert a forwarding block
on the normal edge. The invoke result is available there. The edit retargets
the normal destination's PHIs and keeps the unwind edge and its PHIs intact.
Pass the returned anchor to `builder_before` to insert on the normal edge.
For another block, `block.first_insertion_anchor()?` finds the insertion
anchor after its PHIs and EH pad, when present. A block ending in
`catchswitch` has no such anchor.
The [invoke spill example](../crates/llvmkit-ir/examples/checked-transforms/src/spill_invoke.rs) uses
these APIs to allocate a stack slot, spill and reload on the normal edge,
and supply the reload to a successor PHI.

Use `FunctionCfg::critical_edges` to find edges that may need a forwarding
block before inserting a spill or reload. `ParallelPredecessors` controls
whether repeated incoming edges count separately. For `callbr`, use
`edit_callbr(block)?.split_default(name)` or
`edit_callbr(block)?.split_indirect(index, name)`. The indirect editor
accepts inline-assembly label edges. Targets requiring
`llvm.callbr.landingpad` remain direct destinations.

Capture an owned target while reading the instruction. A target can leave
a read phase without borrowing the IR. An ordinary `Use` records the
endpoints and index for inspection, but cannot prove they stayed current.

- For a binary operation, floating-point negation, floating-point comparison,
  load or store, capture `let target = non_terminator.operand_target(index)?;`.
  Apply `editor.replace_operand_erased(&target, replacement)?;` to edit
  exactly that occurrence. The editor checks the original operand and
  the replacement's exact type and dominance. A replacement must respect
  the alignment and access flags of a memory instruction.
- For a PHI, capture `let target = phi.incoming_target(predecessor, old)?;`.
  Apply `editor.replace_phi_incoming_erased(&target, replacement)?;`.
  The editor checks availability on the predecessor edge and changes
  all parallel contributions from that predecessor together.

The editor checks the user's identity, placement and revision before writing.
Changing the instruction and restoring its old operand still expires the
observation. Acquire a new target for a second edit of the same instruction.
A no-op leaves the target current. A change to reachable metadata also
expires the observation. Attach any other computation match with
`target.depending_on(other)` and the analysis revision used for the decision
with `target.with_analysis(read)?` before leaving the read phase. An
occurrence on its own makes no claim about neighbouring instructions.
The computation match includes its neighbours. None of these checks
establishes that a replacement is semantically equivalent.

During a worklist walk, apply either target through the mutable
`WorklistScope` returned by `editor.worklist()?`. This exclusively borrows the
patch. Call `step()?`, `erase`, `replace_all_uses` and `constant_fold_instruction` on the
scope until the traversal finishes. Its replacement methods
use the same checks and schedule the user and previous definition again
when the operand changes.

Use `repair_ssa_erased` on a body or CFG editor to compute a value from
`SsaDefinition`s. Choose `SsaPosition::EndOfBlock` for a block-end value and
`SsaPosition::BeforeLocalDefinition` for its live-in value. For a PHI
incoming, query the predecessor and use the checked PHI editor to install
the result. The query reuses matching PHIs and inserts any missing PHIs as
one batch. A path with no supplied definition contributes poison.
Supply definitions that are available at the end of their block. An
`invoke` result is available through its normal edge, so register it in a
block dominated by that edge. Debug-variable records and general opcode
rewriting have their own rules and are outside the reaching-value query.

Use `instruction.as_computation()` to recognize a supported computation,
then pass it to `FnPatch::clone_computation_before`. The clone has independent
operands and use-list entries. It retains the original flags and debug location.

`FnReshape::clone_computation_region` duplicates a single-entry region
behind an existing unconditional branch. Supply the included blocks
and an `i1` condition safe to evaluate as a branch. The editor installs
the cloned blocks, remaps their PHIs and operands, and extends the exit
PHIs. The result maps original block and instruction IDs to their
clones. Debug locations and direct-value debug records travel with the
cloned instructions. Escaping SSA definitions require an exit PHI.
Assignment-tracking records and attachments requiring metadata remapping
are rejected before editing.
The [loop cloning example](../crates/llvmkit-ir/examples/checked-transforms/src/clone_loop.rs) shows
the remapped loop-carried PHI, exit PHI, and direct debug value.

## Analyze memory and calls

| Input or query | What it provides |
|---|---|
| `VerifiedRead` | Instruction effects and concrete access locations in verified IR |
| `AAResults` | Function-scoped `alias`, `mod_ref`, and `mod_ref_at` queries |
| `MemorySsaRead` | Memory versions, phi inputs, and conservative load clobbers |
| `CallGraphRead` | Direct calls, callback edges, external edges, and recursive components |
| `GlobalsModRefRead` | Function summaries and call-site effects for tracked globals |

Within a module handler, open a function query with
`AAResults::with_basic_aa` and lend it the cached module result with
`with_globals_mod_ref(&globals)`. The composed function query can narrow
a call's effects at a particular location. Its borrow ends with the module
read. Standalone function handlers currently use their configured function
providers. Automatic module-provider access from those handlers is
[future work](future-work.md).

Run the [global memory effects example](../llvmkit/examples/global_memory_effects/README.md)
to see a call modify one global and leave another alone. The example
distinguishes an unknown summary from a proven lack of effects.

```sh
cargo +1.96.0 run --locked -p global_memory_effects
```

The [POSIX race scanner example](../llvmkit/examples/posix_race_scan/README.md)
uses verified memory locations and the module's data layout to compute the
bytes touched by each worker. Function-scoped alias queries apply within a
single function. To compare workers from different functions, the scanner
resolves each supported pointer to a global and checks whether their byte
ranges overlap.

## Run a pipeline

- **Single pass.** Use `run_function_pass` or `run_module_pass` with an
  `Analyses` bundle.
- **Known sequence.** Use `function_pipeline((...))` or
  `module_pipeline((...))`. The `for_each_function` adapter runs a
  function pipeline inside a module pipeline.
- **Runtime sequence.** Use the `DynFunctionPipeline` or
  `DynModulePipeline` container. Their read-only counterparts accept
  inspection passes and return a verified module. The transform
  containers return an unverified module.

The transforms crate parses textual pipelines over the registered subset:

```rust
use llvmkit::ir::DynBrand;
use llvmkit::transforms::parse_module_pass_pipeline;

fn main() {
    let _pipeline = parse_module_pass_pipeline::<DynBrand>(
        "function(require<domtree>,instsimplify,dce,verify<memoryssa>)",
    )
    .expect("registered pipeline");
}
```

The [textual pass registry](../crates/llvmkit-transforms/src/passes/pass_builder.rs)
also includes `aa-eval`, `print<memoryssa>`, and module-level `debugify`.
Rust callers can use `evaluate_aliases` for an owned report and
`eliminate_redundant_loads()` for the MemorySSA-based transform. The
[roadmap](../ROADMAP.md) tracks work toward upstream optimization pipelines.

## Lower-level pass API

`FunctionPass` and `ModulePass` are the underlying traits. For a
context-based implementation, `Access` chooses the capability and
`Requires` names the prefetched analyses. Implement the traits directly when
a pass carries state across invocations or needs to specify `REQUIRED`. See the
[function and module pass traits](../crates/llvmkit-ir/src/pass_manager.rs)
and [capability example](../llvmkit/examples/pass_manager_demo/README.md).

`PassInstrumentationCallbacks` can observe pass and analysis events. A
before-pass callback can skip optional passes. The traits' `REQUIRED`
constant marks a pass that runs even when a callback requests a skip.
See the [callback API](../crates/llvmkit-ir/src/pass_instrumentation.rs).

Use the recovering driver when an application needs the module after a pass
error. Successful builder calls take effect immediately.

```rust,ignore
match run_function_pass_recover(pass, module, function, &mut analyses) {
    Ok(module) => use_result(module),
    Err(failure) => handle_failure(failure.module, failure.cause),
}
```

In an inspection handler, advanced consumers can share one function scope
between independently injected analyses.

```rust,ignore
fn inspect<'module, 'function, B: ModuleBrand>(
    dom: Dominators<'_, B, InFunction<'module, 'function>>,
    memory: MemorySsaRead<'_, B, InFunction<'module, 'function>>,
) -> IrResult<()> {
    for block in dom.reachable_blocks() {
        let accesses = memory.accesses(block);
        inspect_accesses(accesses)?;
    }
    Ok(())
}
```

Pass `inspect` to `inspect_function` as usual. The driver supplies the common
identity for that invocation. Save a block's ID when you need to refer to it
later.
