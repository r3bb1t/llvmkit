//! Test-only adapter for the optimizer invocations in tests/upstream.

use std::env;
use std::error::Error;
use std::fs;
use std::io::{self, Read, Write};

use llvmkit_asmparser::parse_into;
use llvmkit_ir::{AAManager, Analyses, Module};
use llvmkit_transforms::{AliasEvaluationOutput, parse_module_pass_pipeline_with_alias_output};

enum Output {
    Bitcode,
    Assembly,
    Disabled,
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut pipeline = None;
    let mut input_file = None;
    let mut basic_aa = false;
    let mut assembly = false;
    let mut disable_output = false;
    let mut alias_output = AliasEvaluationOutput::Summary;
    let mut pending_options = Vec::new();
    for argument in env::args().skip(1) {
        match argument.as_str() {
            "-S" => assembly = true,
            "-disable-output" => disable_output = true,
            "-aa-pipeline=basic-aa" => basic_aa = true,
            "-print-all-alias-modref-info" => {
                alias_output = AliasEvaluationOutput::QueriesAndSummary
            }
            "-" => {}
            _ if argument.starts_with("-passes=") => {
                pipeline = argument.strip_prefix("-passes=").map(str::to_owned);
            }
            _ if argument.starts_with('-') => pending_options.push(argument),
            _ if input_file.is_none() => input_file = Some(argument),
            _ => return Err(format!("extra input file {argument}").into()),
        }
    }

    let pipeline = pipeline.ok_or("missing -passes=")?;
    let mut passes = parse_module_pass_pipeline_with_alias_output(&pipeline, alias_output)
        .map_err(|error| format!("-passes={pipeline}: {error}"))?;
    if !pending_options.is_empty() {
        return Err(format!(
            "unsupported optimizer options: {}",
            pending_options.join(", ")
        )
        .into());
    }

    let output = if disable_output {
        Output::Disabled
    } else if assembly {
        Output::Assembly
    } else {
        Output::Bitcode
    };
    if matches!(output, Output::Bitcode) {
        return Err("unsupported optimizer output: bitcode".into());
    }

    let name = input_file.as_deref().unwrap_or("<stdin>");
    let source = if let Some(path) = &input_file {
        fs::read(path)?
    } else {
        let mut source = Vec::new();
        io::stdin().read_to_end(&mut source)?;
        source
    };
    let module = parse_into(Module::dynamic(name), source)?;
    if module.source_filename().is_none() {
        module.set_source_filename(name);
    }
    let module = module.verify()?;
    let mut analyses = Analyses::new();
    if basic_aa {
        // The modeled AAManager default installs the BasicAA provider.
        analyses.register_function_analysis(AAManager::default());
    }
    let module = passes.run(module, &mut analyses)?.verify()?;
    if matches!(output, Output::Assembly) {
        write!(io::stdout().lock(), "{module}")?;
    }
    Ok(())
}
