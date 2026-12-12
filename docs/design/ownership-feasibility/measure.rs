//! Standalone A/B harness. Compile against the release artifacts of each revision.
#![allow(dead_code)]

#[path = "../../../crates/llvmkit-ir/examples/checked-transforms/src/clone_loop.rs"]
mod clone_loop;
#[path = "../../../crates/llvmkit-ir/examples/checked-transforms/src/debug_info.rs"]
mod debug_info;
#[path = "../../../crates/llvmkit-ir/examples/lifter_session/src/main.rs"]
mod lifter;
#[path = "../../../crates/llvmkit-ir/examples/checked-transforms/src/spill_invoke.rs"]
mod spill_invoke;

use llvmkit_ir::ir_builder::PositionedAtEnd;
use llvmkit_ir::ir_builder::no_folder::NoFolder;
use llvmkit_ir::{
    Analyses, Dyn, DynBrand, FnCx, FnReport, FunctionId, FunctionPass, IntValueId, IrBuilder,
    IrResult, Linkage, MemorySsaRead, Module, PatchBody, Verified, inspect_function,
    run_function_pass,
};
use std::hint::black_box;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Before,
    After,
}

type Int = IntValueId<i32, DynBrand>;
type Owned = Module<DynBrand, Verified>;
const SUM: &str = if cfg!(unnamed) { "" } else { "sum" };
const SAME: &str = if cfg!(unnamed) { "" } else { "same" };

#[inline(never)]
fn emit_checked(
    builder: &IrBuilder<'_, '_, DynBrand, NoFolder, PositionedAtEnd, Dyn>,
    left: Int,
    right: Int,
) -> IrResult<Int> {
    builder.int_add(left, right, SUM)
}

#[cfg(scoped)]
#[inline(never)]
fn emit_available<'point, 'context, F: llvmkit_ir::IrBuilderFolder<'context, DynBrand>>(
    builder: &IrBuilder<
        '_,
        'context,
        DynBrand,
        F,
        llvmkit_ir::ir_builder::At<'point, PositionedAtEnd>,
        Dyn,
    >,
    left: llvmkit_ir::Available<'point, Int>,
    right: llvmkit_ir::Available<'point, Int>,
) -> IrResult<llvmkit_ir::Available<'point, Int>> {
    builder.int_add(left, right, SUM)
}

fn arithmetic(scoped: bool) -> IrResult<Owned> {
    let mut module = Module::dynamic("arithmetic");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.add_typed_function::<i32, (i32, i32), _>("arith", Linkage::External)?;
    let view = ir.view(function);
    let (left, right) = view.params();
    let entry = view.as_function().as_dyn().append_basic_block(ir, "entry");
    #[cfg_attr(not(scoped), allow(unused_mut))]
    let mut builder =
        IrBuilder::<_, _, _, Dyn>::with_folder(&mut layout, NoFolder).try_position_at_end(entry)?;
    let chain = |mut current, right| -> IrResult<_> {
        for _ in 0..768 {
            current = emit_checked(&builder, current, right)?;
            builder.icmp_eq(current, right, SAME)?;
        }
        Ok(current)
    };
    #[cfg(scoped)]
    let result = if scoped {
        builder.with_position(|position| {
            let mut current = position.available_value(left.id())?;
            let right = position.available_value(right.id())?;
            for _ in 0..768 {
                current = emit_available(position, current, right)?;
                position.icmp_eq(current, right, SAME)?;
            }
            Ok(current.id())
        })?
    } else {
        chain(left.id(), right.id())?
    };
    #[cfg(not(scoped))]
    let result = {
        assert!(!scoped);
        chain(left.id(), right.id())?
    };
    builder.ret(result)?;
    module.verify()
}

fn lift() -> IrResult<Owned> {
    let mut session = lifter::LifterSession::new(Module::dynamic("lifted"), lifter::PROGRAM)?;
    assert_eq!(lifter::drive(&mut session, false)?, lifter::PROGRAM.len());
    session.finish()
}

fn memory() -> IrResult<(Owned, FunctionId<Dyn, DynBrand>)> {
    let mut module = Module::dynamic("memory");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.add_typed_function::<i32, (), _>("memory", Linkage::External)?;
    let entry = ir.view(function).append_basic_block(ir, "entry");
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let first = builder.alloca(ir.array_type_n::<i32, 2>(), "slots")?;
    let second = builder.inbounds_gep(
        ir.i32_type(),
        first,
        [ir.i32_type().const_int(1_u32).as_dyn()],
        "second",
    )?;
    builder.store(ir.i32_type().const_int(1_u32), first)?;
    let mut last = builder.int_load::<i32, _, _>(first, "load")?;
    for _ in 0..96 {
        builder.store(ir.i32_type().const_int(2_u32), second)?;
        last = builder.int_load::<i32, _, _>(first, "load")?;
    }
    builder.ret(last)?;
    Ok((module.verify()?, function.as_function().as_dyn()))
}

fn read_memory(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
    for block in memory.function().basic_blocks() {
        for instruction in block.instructions() {
            black_box(memory.access(instruction.to_erased().id()));
        }
    }
    Ok(())
}

struct Instrument {
    input: Int,
    scoped: bool,
}

impl FunctionPass<DynBrand> for Instrument {
    type Access = PatchBody;
    type Requires = ();
    const NAME: &'static str = "sample-instrumentation";

    fn run<'edit, 'context>(
        &mut self,
        context: FnCx<'edit, '_, 'context, DynBrand, PatchBody, ()>,
    ) -> IrResult<FnReport<DynBrand>>
    where
        'context: 'edit,
        Self: 'context,
    {
        let mut editor = context.mutate();
        let entry = editor.function().entry_block().expect("definition");
        // Snapshot the sites before inserting new instructions.
        let sites: Vec<_> = entry.placed_instructions().collect();
        for site in sites {
            #[cfg_attr(not(scoped), allow(unused_mut))]
            let mut builder = editor.builder_before(site)?;
            #[cfg(scoped)]
            if self.scoped {
                builder.with_position(|position| {
                    let input = position.available_value(self.input)?;
                    let probe = position.int_add(input, 1i32, "probe")?;
                    position.icmp_eq(probe, 0i32, "seen")?;
                    Ok(())
                })?;
                continue;
            }
            assert!(!self.scoped);
            let probe = builder.int_add(self.input, 1i32, "probe")?;
            builder.icmp_eq(probe, 0i32, "seen")?;
        }
        Ok(editor.done())
    }
}

fn instrument(scoped: bool) -> IrResult<Owned> {
    let mut module = Module::dynamic("instrument");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.add_typed_function::<i32, (i32,), _>("instrument", Linkage::External)?;
    let view = ir.view(function);
    let (param,) = view.params();
    let input = param.id();
    let entry = view.as_function().append_basic_block(ir, "entry");
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let mut last = input;
    for _ in 0..96 {
        last = builder.int_add(last, 2i32, "compute")?;
    }
    builder.ret(last)?;
    run_function_pass(
        Instrument { input, scoped },
        module.verify()?,
        function.as_function(),
        &mut Analyses::new(),
    )?
    .verify()
}

fn fold() -> IrResult<Owned> {
    let mut module = Module::dynamic("folding");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.add_typed_function::<bool, (i32,), _>("fold", Linkage::External)?;
    let view = ir.view(function);
    let (input,) = view.params();
    let entry = view.as_function().append_basic_block(ir, "entry");
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let folded = builder.int_add(1i32, 2i32, "sum")?;
    let sum = builder.int_add(input, folded, "sum")?;
    let equal = builder.icmp_eq(sum, 0i32, "equal")?;
    builder.ret(equal)?;
    module.verify()
}

fn measure(workload: &str, repeats: u32) -> Result<(Duration, Owned), Box<dyn std::error::Error>> {
    if workload == "warm" {
        let (mut module, function) = memory()?;
        let mut analyses = Analyses::new();
        module = run_function_pass(
            inspect_function(read_memory),
            module,
            function,
            &mut analyses,
        )?;
        let start = Instant::now();
        for _ in 0..repeats {
            module = run_function_pass(
                inspect_function(read_memory),
                module,
                function,
                &mut analyses,
            )?;
        }
        return Ok((start.elapsed(), module));
    }

    let run: fn() -> IrResult<Owned> = match workload {
        "arithmetic" => || arithmetic(false),
        "scoped" => || arithmetic(true),
        "lifting" => lift,
        "clone-loop" => || clone_loop::run(Output::After),
        "spill-invoke" => || spill_invoke::run(Output::After),
        "instrument" => || instrument(false),
        "scoped-instrument" => || instrument(true),
        "fold" => fold,
        _ => return Err(format!("unknown workload {workload}").into()),
    };
    black_box(run()?);
    let start = Instant::now();
    for _ in 1..repeats {
        black_box(run()?);
    }
    let module = black_box(run()?);
    Ok((start.elapsed(), module))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let workload = args.next().ok_or("supply a workload")?;
    let repeats = args.next().ok_or("supply a repeat count")?.parse::<u32>()?;
    assert!(repeats > 0);
    let (elapsed, module) = measure(&workload, repeats)?;
    if args.next().as_deref() == Some("ir") {
        print!("{module}");
    } else {
        println!("{}", elapsed.as_nanos());
    }
    Ok(())
}
