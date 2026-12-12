//! Controls for the warm MemorySSA case from ownership-feasibility/measure.rs.
//! Each timed region begins with the same analysis already cached.
use llvmkit_ir::{
    Analyses, Dyn, DynBrand, FunctionId, IrBuilder, IrResult, Linkage, MemorySsaRead, Module,
    Verified, inspect_function, run_function_pass,
};
use std::hint::black_box;
use std::time::Instant;

type Owned = Module<DynBrand, Verified>;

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

fn acquire(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
    black_box(memory);
    Ok(())
}

fn walk(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
    for block in memory.function().basic_blocks() {
        for instruction in block.instructions() {
            black_box(instruction.to_erased().id());
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let case = args.next().ok_or("missing workload")?;
    let repeats: u32 = args.next().ok_or("missing repetitions")?.parse()?;
    if repeats == 0 {
        return Err("positive repetitions required".into());
    }
    let handler: fn(MemorySsaRead<'_, DynBrand>) -> IrResult<()> = match case.as_str() {
        "acquire" => acquire,
        "walk" => walk,
        "lookup" => read_memory,
        _ => return Err("unknown workload".into()),
    };
    let (mut module, function) = memory()?;
    let mut analyses = Analyses::new();
    module = run_function_pass(inspect_function(handler), module, function, &mut analyses)?;
    let start = Instant::now();
    for _ in 0..repeats {
        module = run_function_pass(inspect_function(handler), module, function, &mut analyses)?;
    }
    let elapsed = start.elapsed();
    if args.next().as_deref() == Some("ir") {
        print!("{module}");
    } else {
        println!("{}", elapsed.as_nanos());
    }
    Ok(())
}
