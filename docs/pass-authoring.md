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
    for block in function.basic_blocks() {
        for instruction in block.instructions() {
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
the IR, see [authored_pass.rs](../crates/llvmkit-ir/examples/authored_pass.rs).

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

Run the [global memory effects example](../crates/llvmkit-asmparser/examples/global_memory_effects.rs)
to see a call modify one global and leave another alone. The example
distinguishes an unknown summary from a proven lack of effects.

```sh
cargo +1.96.0 run -p llvmkit-asmparser --example global_memory_effects
```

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
`Requires` names the prefetched analyses. The `#[function_pass]` and
`#[module_pass]` macros reduce that trait boilerplate. See the
[function and module pass traits](../crates/llvmkit-ir/src/pass_manager.rs)
and [capability example](../crates/llvmkit-ir/examples/pass_manager_demo.rs).

`PassInstrumentationCallbacks` can observe pass and analysis events. A
before-pass callback can skip optional passes. The traits' `REQUIRED`
constant marks a pass that runs even when a callback requests a skip.
See the [callback API](../crates/llvmkit-ir/src/pass_instrumentation.rs).
