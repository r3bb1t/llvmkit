//! Test-only adapter for the optimizer invocations in tests/upstream.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use llvmkit::asmparser::parse_into;
use llvmkit::ir::{AAManager, Analyses, Module};
use llvmkit::transforms::{AliasEvaluationOutput, parse_module_pass_pipeline_with_alias_output};

#[derive(Clone, Copy, ValueEnum)]
enum AliasPipeline {
    BasicAa,
}

enum Output {
    Assembly,
    Disabled,
}

#[derive(Parser)]
#[command(about = "Run a textual optimizer pipeline for an upstream fixture")]
struct Arguments {
    /// Textual pass pipeline.
    #[arg(long, require_equals = true)]
    passes: String,
    #[arg(long, require_equals = true, value_enum)]
    aa_pipeline: Option<AliasPipeline>,
    /// Write textual LLVM IR.
    #[arg(short = 'S')]
    assembly: bool,
    #[arg(long)]
    disable_output: bool,
    #[arg(long)]
    print_all_alias_modref_info: bool,
    /// Input IR path, or '-' for standard input.
    input: Option<PathBuf>,
}

// LLVM fixtures use opt's single-dash spelling for these long options.
fn opt_option(argument: OsString) -> OsString {
    match argument.to_str() {
        Some("-disable-output" | "-print-all-alias-modref-info") => {
            let mut long = OsString::from("-");
            long.push(argument);
            long
        }
        Some(value) if value.starts_with("-passes=") || value.starts_with("-aa-pipeline=") => {
            let mut long = OsString::from("-");
            long.push(argument);
            long
        }
        _ => argument,
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut command_line = env::args_os();
    let executable = command_line.next();
    let arguments =
        Arguments::parse_from(executable.into_iter().chain(command_line.map(opt_option)));
    let alias_output = if arguments.print_all_alias_modref_info {
        AliasEvaluationOutput::QueriesAndSummary
    } else {
        AliasEvaluationOutput::Summary
    };
    let pipeline = arguments.passes;
    let mut passes = parse_module_pass_pipeline_with_alias_output(&pipeline, alias_output)
        .map_err(|error| format!("-passes={pipeline}: {error}"))?;
    let output = if arguments.disable_output {
        Output::Disabled
    } else if arguments.assembly {
        Output::Assembly
    } else {
        return Err("unsupported optimizer output: bitcode".into());
    };

    let input = arguments.input.filter(|path| path.as_os_str() != "-");
    let name = input
        .as_ref()
        .map_or_else(|| "<stdin>".into(), |path| path.to_string_lossy());
    let source = if let Some(path) = &input {
        fs::read(path)?
    } else {
        let mut source = Vec::new();
        io::stdin().read_to_end(&mut source)?;
        source
    };
    let mut module = parse_into(Module::dynamic(name.as_ref())?, source)?;
    if module.source_filename().is_none() {
        module.layout_token().set_source_filename(name.as_ref())?;
    }
    let module = module.verify()?;
    let mut analyses = Analyses::new();
    if matches!(arguments.aa_pipeline, Some(AliasPipeline::BasicAa)) {
        // The modeled AAManager default installs the BasicAA provider.
        analyses.register_function_analysis(AAManager::default());
    }
    let module = passes.run(module, &mut analyses)?.verify()?;
    if matches!(output, Output::Assembly) {
        write!(io::stdout().lock(), "{module}")?;
    }
    Ok(())
}
