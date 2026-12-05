//! Parse an LLVM IR `.ll` file from disk and print the round-tripped module.
//!
//! Companion to `lex_file`; the same single-I/O-round-trip
//! pattern (read into `Vec<u8>`, hand the slice to the parser) but exercising
//! the full module-level grammar instead of stopping at the token stream.
//!
//! Usage:
//!     cargo +1.96.0 run --locked -p parse_file -- path/to/file.ll
//!
//! On success: prints the parsed [`llvmkit::ir::Module`] via its `Display`
//! impl (the AsmWriter), giving a textual round-trip of the module (a `^N`
//! module summary index in the input is skipped, since `Parser::new` builds
//! no `ModuleSummaryIndex`). On a lex/parse error, prints a
//! `path:line:col: message` diagnostic, the offending source line and a caret
//! underline, against a [`SourceMap`] over the original bytes, and exits with
//! status 1.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser as _;
use llvmkit::asmparser::ll_parser::Parser;
use llvmkit::asmparser::parse_error::ParseError;
use llvmkit::ir::module_new;
use llvmkit::support::SourceMap;

#[derive(clap::Parser)]
#[command(about = "Parse and print an LLVM IR module")]
struct Arguments {
    /// Path to a textual LLVM IR file.
    path: PathBuf,
}

fn main() -> ExitCode {
    let Arguments { path } = Arguments::parse();

    // Single I/O round-trip — the parser borrows from this slice for its
    // entire run.
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: cannot read {}: {e}", path.display());
            return ExitCode::from(1);
        }
    };

    // The module owns every arena the parse fills, so parser state dies with
    // it (mirrors upstream `LLVMContext` ownership).
    let module_name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("input");
    let mut module = module_new!(module_name).expect("fresh module");
    // The parser owns the module's layout token while it runs; `m` is the
    // module reference that outlives the parser.
    let key = module.layout_token();
    let m = key.module();
    let parser = match Parser::new(&bytes, key) {
        Ok(p) => p,
        Err(err) => {
            report_error(&path, &bytes, &err);
            return ExitCode::from(1);
        }
    };

    match parser.parse_module() {
        Ok(_parsed) => {
            // `_parsed.slot_mapping` carries the numbered and named slot
            // tables for follow-on `parse_type_with_slots` /
            // `parse_constant_value_with_slots` calls; this example just
            // round-trips the module.
            print!("{m}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            report_error(&path, &bytes, &err);
            ExitCode::from(1)
        }
    }
}

fn report_error(path: &Path, src: &[u8], err: &ParseError) {
    let sm = SourceMap::new(src);
    let span = err.loc();
    let at = sm.line_col(span.start);
    eprintln!("{path}:{at}: {err}", path = path.display());
    if let Some(line_bytes) = sm.line_text(at.line) {
        eprintln!("  | {}", String::from_utf8_lossy(line_bytes));
        let underline_len = usize::try_from(span.end.saturating_sub(span.start))
            .unwrap_or(1)
            .max(1);
        eprintln!(
            "  | {pad}{caret}",
            pad = " ".repeat(usize::try_from(at.column.saturating_sub(1)).unwrap_or(0)),
            caret = "^".repeat(underline_len)
        );
    }
}
