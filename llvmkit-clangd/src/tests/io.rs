use crate::clang::lex::lexer::{SOURCE_BYTE_LIMIT, validate_source_length};
use crate::support::lex::read_source;
use crate::{
    Language, LanguageOptions, LexError, OpenClStandard, ReadLexError, Span, TokenKind,
    TokenStream, cook, lex, lex_owned, lex_reader, strip_comments,
};
use std::fmt;
use std::io::{self, Cursor, Read, Write};

struct ShortReader<Reader> {
    reader: Reader,
    width: usize,
}

impl<Reader: Read> Read for ShortReader<Reader> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let len = buffer.len().min(self.width);
        self.reader.read(&mut buffer[..len])
    }
}

fn assert_same_tokens<Stage>(left: &TokenStream<'_, Stage>, right: &TokenStream<'_, Stage>) {
    assert_eq!(left.source(), right.source());
    assert_eq!(left.len(), right.len());
    for (left, right) in left.tokens().zip(right.tokens()) {
        assert_eq!(left.kind(), right.kind());
        assert_eq!(left.text(), right.text());
        assert_eq!(left.span(), right.span());
        assert_eq!(left.line(), right.line());
        assert_eq!(left.indent(), right.indent());
        assert_eq!(left.index(), right.index());
        assert_eq!(left.original_index(), right.original_index());
        assert_eq!(
            left.starts_preprocessor_line(),
            right.starts_preprocessor_line()
        );
        assert_eq!(left.needs_cleaning(), right.needs_cleaning());
    }
}

/// Rust ownership and reader projection of `clang/test/Lexer/escape_newline_unicode.c`:
/// the `a` splice before `ス` survives as one token when reads bisect both sequences.
#[test]
fn borrowed_owned_and_short_reads_agree() {
    let source = b"a\\\n\xE3\x82\xB9";
    let options = LanguageOptions::default();
    let raw = lex(source.as_slice(), &options).unwrap();
    assert_eq!(raw.front().text(), source);
    assert_eq!(raw.front().kind(), TokenKind::RawIdentifier);
    assert!(raw.front().needs_cleaning());
    assert_eq!(cook(&raw).front().text(), "aス".as_bytes());
    let string = String::from_utf8(source.to_vec()).unwrap();
    assert_same_tokens(&raw, &lex(&string, &options).unwrap());
    assert_same_tokens(&raw, &lex_owned(string, &options).unwrap());
    let moved = source.to_vec();
    assert_same_tokens(&raw, &lex_owned(moved, &options).unwrap());
    assert_same_tokens(&raw, &lex_reader(Cursor::new(source), &options).unwrap());
    assert_same_tokens(
        &raw,
        &lex_reader(
            ShortReader {
                reader: Cursor::new(source),
                width: 1,
            },
            &options,
        )
        .unwrap(),
    );
    let empty = lex_reader(Cursor::new(b""), &options).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.front().kind(), TokenKind::EndOfFile);
}

#[derive(Debug)]
struct PrefixFailed;

impl fmt::Display for PrefixFailed {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("prefix read failed")
    }
}

impl std::error::Error for PrefixFailed {}

struct FailingReader {
    prefix: &'static [u8],
}

impl Read for FailingReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.prefix.is_empty() {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, PrefixFailed));
        }
        self.prefix.read(output)
    }
}

/// Rust I/O boundary for `clang-tools-extra/clangd/support/Lex.cpp::lex`:
/// a partial read with an error cannot be mistaken for a complete source buffer.
#[test]
fn reader_preserves_a_failure_after_the_prefix() {
    let reader = FailingReader { prefix: b"int a;" };
    let error = lex_reader(reader, &LanguageOptions::default()).unwrap_err();
    let ReadLexError::Io(error) = error else {
        panic!("expected the reader error, got {error}");
    };
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    assert!(error.get_ref().unwrap().is::<PrefixFailed>());
}

/// Rust-only allocation boundary for `clang-tools-extra/clangd/support/Lex.cpp::lex`
/// and `clang/include/clang/Basic/SourceLocation.h::SourceLocation::getLocWithOffset`.
/// Using a smaller ceiling exercises the final buffer window without a large allocation.
#[test]
fn reader_probes_past_the_limit_without_growing_its_buffer() {
    let input = vec![b' '; 12_002];
    let limit = 12_000;
    let length = usize::try_from(limit).unwrap();
    let exact = read_source(&input[..length], limit).unwrap();
    assert_eq!(exact, input[..length]);
    assert!(exact.capacity() <= length);

    let mut oversized = input.as_slice();
    let error = read_source(&mut oversized, limit).unwrap_err();
    assert!(matches!(
        error,
        ReadLexError::Lex(LexError::SourceTooLarge { limit: exceeded }) if exceeded == limit
    ));
    assert_eq!(oversized, b" ");

    let error = read_source(FailingReader { prefix: b"int a;" }, 6).unwrap_err();
    let ReadLexError::Io(error) = error else {
        panic!("expected the reader error at the limit, got {error}");
    };
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    assert!(error.get_ref().unwrap().is::<PrefixFailed>());
}

struct FailingWriter {
    saved: Vec<u8>,
}

impl Write for FailingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.saved.is_empty() {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, PrefixFailed));
        }
        self.saved.extend(bytes.first());
        Ok(self.saved.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Rust `Write` boundary for `clang-tools-extra/clangd/support/Token.cpp::TokenStream::print`:
/// an error after a short write is preserved instead of dropping the unwritten bytes.
#[test]
fn print_propagates_a_failing_writer() {
    let stream = lex(b"int a;", &LanguageOptions::default()).unwrap();
    let mut writer = FailingWriter { saved: Vec::new() };
    let error = stream.print(&mut writer).unwrap_err();
    assert_eq!(writer.saved, b"i");
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert!(error.get_ref().unwrap().is::<PrefixFailed>());
}

/// `clang/include/clang/Basic/SourceLocation.h::SourceLocation::getLocWithOffset`
/// reserves the macro ID bit; the Rust boundary is checked without allocating the buffer.
#[test]
fn source_length_keeps_eof_in_the_physical_location_domain() {
    let limit = usize::try_from(SOURCE_BYTE_LIMIT).unwrap();
    assert_eq!(validate_source_length(limit), Ok(()));
    assert_eq!(
        validate_source_length(limit + 1),
        Err(LexError::SourceTooLarge {
            limit: SOURCE_BYTE_LIMIT
        })
    );
}

/// Derived projection of `clang/test/SemaOpenCL/unsupported.cl::no_logxor`:
/// the reader preserves the raw lexer's typed error rather than classifying it as I/O.
#[test]
fn reader_preserves_the_lexer_error() {
    let options = LanguageOptions::new(Language::OpenCl(OpenClStandard::Unspecified));
    let error = lex_reader(Cursor::new(b"^^"), &options).unwrap_err();
    assert!(
        matches!(error, ReadLexError::Lex(LexError::OpenClLogicalExclusiveOr { span }) if span == Span::single(1))
    );
}

/// Rust ownership lock for `clang-tools-extra/clangd/support/{Lex,Token}.cpp`
/// (`cook`, `stripComments`): filtered views share both source and cleaned storage.
#[test]
fn filtered_owned_stream_outlives_the_reader_and_parents() {
    fn owned<Value: Send + 'static>(value: Value) -> Value {
        value
    }
    let stream = {
        let source = b"/* foo */i\\\nn\\\nt a; // more comments".to_vec();
        let mut reader = Cursor::new(&source);
        let raw = lex_reader(&mut reader, &LanguageOptions::default()).unwrap();
        let cooked = cook(&raw);
        owned(strip_comments(&cooked))
    };
    assert_eq!(stream.front().kind(), TokenKind::KeywordInt);
    assert_eq!(stream.front().text(), b"int");
    assert_eq!(stream.token(1).unwrap().text(), b"a");
    let mut output = Vec::new();
    stream.print(&mut output).unwrap();
    assert_eq!(output, b"int\na;\n");
}
