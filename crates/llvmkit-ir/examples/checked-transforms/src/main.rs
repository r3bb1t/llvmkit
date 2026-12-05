//! Build, transform, verify, and print sample LLVM IR.

mod clone_loop;
mod debug_info;
mod spill_invoke;

use clap::{Parser, ValueEnum};
use llvmkit_ir::IrResult;

#[derive(Clone, Copy, ValueEnum)]
enum Demo {
    SpillInvoke,
    CloneLoop,
}

#[derive(Parser)]
#[command(about = "Build, transform, verify, and print sample LLVM IR")]
struct Arguments {
    #[arg(value_enum)]
    demo: Demo,
    /// Print the IR before applying the transformation.
    #[arg(long)]
    before: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Before,
    After,
}

fn main() -> IrResult<()> {
    let arguments = Arguments::parse();
    let output = if arguments.before {
        Output::Before
    } else {
        Output::After
    };
    let module = match arguments.demo {
        Demo::SpillInvoke => spill_invoke::run(output)?,
        Demo::CloneLoop => clone_loop::run(output)?,
    };
    print!("{module}");
    Ok(())
}
