//! Lex an LLVM IR `.ll` file from disk and print every token with its
//! source location. The recommended I/O boundary pattern: read once into a
//! `Vec<u8>`, hand the slice to the lexer, drive `next_token` to EOF.
//!
//! Usage:
//!     cargo +1.96.0 run --locked -p lex_file -- path/to/file.ll
//!
//! On a [`LexError`], the example prints a `path:line:col: message` diagnostic
//! (line and column pulled from a [`SourceMap`]), then the offending source
//! line with a caret underline, and exits with status 1. A `Token::Error` is
//! an ordinary `Ok` item to the lexer, so it is printed like any other token.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser as _;
use llvmkit::asmparser::ll_lexer::{LexError, Lexer};
use llvmkit::support::SourceMap;

#[derive(clap::Parser)]
#[command(about = "Print tokens and source locations from LLVM IR")]
struct Arguments {
    /// Path to a textual LLVM IR file.
    path: PathBuf,
}

fn main() -> ExitCode {
    let Arguments { path } = Arguments::parse();

    // Single I/O round-trip — every later operation works on the borrowed slice.
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: cannot read {}: {e}", path.display());
            return ExitCode::from(1);
        }
    };

    let source_map = SourceMap::new(&bytes);
    let mut lexer = Lexer::new(&bytes);
    let mut count = 0usize;

    loop {
        match lexer.next_token() {
            Ok(spanned) => {
                let at = source_map.line_col(spanned.span.start);
                println!(
                    "{path}:{at}  ({s_start}..{s_end})  {tok:?}",
                    path = path.display(),
                    s_start = spanned.span.start,
                    s_end = spanned.span.end,
                    tok = spanned.value,
                );
                if matches!(spanned.value, llvmkit::asmparser::ll_token::Token::Eof) {
                    break;
                }
                count += 1;
            }
            Err(err) => {
                report_error(&path, &source_map, &err);
                return ExitCode::from(1);
            }
        }
    }

    eprintln!("{count} token(s) lexed");
    ExitCode::SUCCESS
}

fn report_error(path: &std::path::Path, sm: &SourceMap<'_>, err: &LexError) {
    let span = err.span();
    let at = sm.line_col(span.start);
    eprintln!("{path}:{at}: {err}", path = path.display());
    if let Some(line) = sm.line_text(at.line) {
        eprintln!("  | {}", String::from_utf8_lossy(line));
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
