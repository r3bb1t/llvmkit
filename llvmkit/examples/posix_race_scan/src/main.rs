mod race;

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use llvmkit::asmparser::{ParseError, parse_dynamic};
use llvmkit::ir::IrError;

#[derive(Parser)]
#[command(about = "Find possible POSIX worker data races in LLVM IR")]
struct Arguments {
    /// Function that starts the worker threads.
    #[arg(long, default_value = "main")]
    entry: String,
    /// Path to a self-contained textual LLVM IR module.
    input: PathBuf,
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("input must define @{0}")]
    MissingDefinition(String),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error(transparent)]
    Ir(#[from] IrError),
}

fn run(arguments: Arguments) -> Result<(), Error> {
    let module = parse_dynamic(std::fs::read(arguments.input)?)?.verify()?;
    let entry = module
        .function_dyn(&arguments.entry)
        .filter(|&id| module.view(id).entry_block().is_some())
        .ok_or(Error::MissingDefinition(arguments.entry))?;
    race::report(module.verified_read(), entry, &mut io::stdout().lock())
}

fn main() -> ExitCode {
    match run(Arguments::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
