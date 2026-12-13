#![forbid(unsafe_code)]

mod race;

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use llvmkit::asmparser::{ParseError, parse_into};
use llvmkit::ir::{BrandError, IrError, module_new};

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
    Brand(#[from] BrandError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error(transparent)]
    Ir(#[from] IrError),
}

fn run(arguments: Arguments) -> Result<(), Error> {
    let input = module_new!("posix_race_scan")?;
    let module = parse_into(input, std::fs::read(arguments.input)?)?.verify()?;
    let Some(entry) = module.function_dyn(&arguments.entry) else {
        return Err(Error::MissingDefinition(arguments.entry));
    };
    if module.resolve(entry)?.entry_block()?.is_none() {
        return Err(Error::MissingDefinition(arguments.entry));
    }
    let scan = race::analyze(module.verified_read(), entry)?;
    scan.write_to(module.as_view(), &mut io::stdout().lock())?;
    Ok(())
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
