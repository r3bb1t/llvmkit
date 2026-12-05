//! Build, transform, verify, and print sample LLVM IR.

mod clone_loop;
mod debug_info;
mod spill_invoke;

use std::env;
use std::process::ExitCode;

use llvmkit_ir::IrResult;

const USAGE: &str = "Usage: checked-transforms <spill-invoke|clone-loop> [--before]";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Before,
    After,
}

fn main() -> IrResult<ExitCode> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let (demo, output) = match arguments.as_slice() {
        [help] if matches!(help.as_str(), "--help" | "-h") => {
            println!("{USAGE}");
            return Ok(ExitCode::SUCCESS);
        }
        [demo] => (demo.as_str(), Output::After),
        [demo, flag] if flag == "--before" => (demo.as_str(), Output::Before),
        _ => {
            eprintln!("{USAGE}");
            return Ok(ExitCode::FAILURE);
        }
    };
    let module = match demo {
        "spill-invoke" => spill_invoke::run(output)?,
        "clone-loop" => clone_loop::run(output)?,
        _ => {
            eprintln!("{USAGE}");
            return Ok(ExitCode::FAILURE);
        }
    };
    print!("{module}");
    Ok(ExitCode::SUCCESS)
}
