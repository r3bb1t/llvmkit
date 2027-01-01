//! clangd's raw and cooked streams (`support/Lex.cpp`, `support/Token.cpp`).

use super::super::clang::basic::identifier_table::IdentifierTable;
use super::super::clang::lex::lexer::{RawLexer, SOURCE_BYTE_LIMIT, get_char_and_size_no_warn};
use super::super::clang::lex::literal_support::expand_ucns;
use super::super::{LanguageOptions, LexError, TokenKind};
use super::token::{
    Cooked, NEEDS_CLEANING, Raw, STARTS_PREPROCESSOR_LINE, Source, Spelling, StoredToken,
    StreamBuilder, TokenStream,
};
use std::io::{self, Read};
use std::sync::Arc;

/// Errors from buffering a reader or lexing its contents.
#[derive(Debug, thiserror::Error)]
pub enum ReadLexError {
    /// The reader failed or the input buffer could not be allocated.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The source exceeded the size limit or the lexer rejected a construct.
    #[error(transparent)]
    Lex(#[from] LexError),
}

/// Lexes a borrowed byte buffer without copying its source spelling.
///
/// The result borrows `source` but takes a snapshot of `options`. Comments
/// are retained, whitespace between tokens is not emitted, and words are
/// unclassified [`TokenKind::RawIdentifier`] tokens. Invalid UTF-8 bytes
/// can be inspected without decoding the input as a string.
///
/// # Errors
///
/// Returns [`LexError::SourceTooLarge`] for input larger than `i32::MAX`
/// bytes, or [`LexError::OpenClLogicalExclusiveOr`] for reserved `^^`.
/// Malformed source can instead yield [`TokenKind::Unknown`].
pub fn lex<'source, SourceBuffer: AsRef<[u8]> + ?Sized>(
    source: &'source SourceBuffer,
    options: &LanguageOptions,
) -> Result<TokenStream<'source, Raw>, LexError> {
    lex_buffer(Source::Borrowed(source.as_ref()), options)
}

/// Lexes owned bytes. An input `Vec<u8>` or `String` moves its buffer into the stream.
///
/// Use this instead of [`lex`] when the stream should outlive the caller's
/// buffer. The stream takes a snapshot of `options`.
///
/// # Errors
///
/// Returns the same [`LexError`] variants as [`lex`].
pub fn lex_owned<SourceBuffer: Into<Vec<u8>>>(
    source: SourceBuffer,
    options: &LanguageOptions,
) -> Result<TokenStream<'static, Raw>, LexError> {
    lex_buffer(Source::Owned(Arc::new(source.into())), options)
}

/// Buffers a reader and lexes the owned source.
///
/// This is not incremental lexing. Accepts a [`Read`], not a path. The
/// returned stream may outlive the reader.
///
/// # Errors
///
/// Returns [`ReadLexError::Io`] for read or input allocation failures and
/// [`ReadLexError::Lex`] for the input failures described by [`lex`]. A read
/// failure after partial input does not return a partial token stream.
///
/// # Example
///
/// Open a `.c` file and dump its cooked tokens:
///
/// ```no_run
/// use llvmkit_clangd::{CStandard, Language, LanguageOptions, cook, lex_reader};
/// use std::fs::File;
///
/// # fn main() -> Result<(), llvmkit_clangd::ReadLexError> {
/// let options = LanguageOptions::new(Language::C(CStandard::C17));
/// let raw = lex_reader(File::open("counter.c")?, &options)?;
/// let tokens = cook(&raw);
/// print!("{tokens}");
/// # Ok(())
/// # }
/// ```
pub fn lex_reader<Reader: Read>(
    reader: Reader,
    options: &LanguageOptions,
) -> Result<TokenStream<'static, Raw>, ReadLexError> {
    Ok(lex_owned(read_source(reader, SOURCE_BYTE_LIMIT)?, options)?)
}

pub(crate) fn read_source<Reader: Read>(
    mut reader: Reader,
    limit: u32,
) -> Result<Vec<u8>, ReadLexError> {
    let mut buffer = Vec::new();
    let mut filled = 0u32;
    loop {
        // Probe before growing. On 32-bit targets the source limit is also
        // Vec's allocation ceiling, so even a one-byte overread must stay
        // outside the allocation. Preserve I/O errors during the EOF probe.
        let mut probe = [0];
        match reader.read(&mut probe) {
            Ok(0) => return Ok(buffer),
            Ok(_) if filled == limit => return Err(LexError::SourceTooLarge { limit }.into()),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        }

        // Give each Take enough spare capacity for its whole window, so
        // read_to_end can't double the buffer past the supported limit.
        let end = filled.saturating_mul(2).max(32).min(limit);
        let extension = end - filled;
        let additional = usize::try_from(extension).map_err(io::Error::other)?;
        buffer
            .try_reserve_exact(additional)
            .map_err(|error| io::Error::new(io::ErrorKind::OutOfMemory, error))?;
        buffer.push(probe[0]);
        if extension != 1 {
            let count = reader
                .by_ref()
                .take(u64::from(extension - 1))
                .read_to_end(&mut buffer)?;
            if count < additional - 1 {
                return Ok(buffer);
            }
        }
        filled = end;
    }
}

fn lex_buffer<'source>(
    storage: Source<'source>,
    options: &LanguageOptions,
) -> Result<TokenStream<'source, Raw>, LexError> {
    let source = storage.as_ref();
    let mut lexer = RawLexer::new(source, options)?;
    let mut output = StreamBuilder::new();
    let mut last_offset = 0;
    let mut index = 0;
    let mut line = 0;
    let mut indent = 0u32;
    loop {
        let token = lexer.lex_from_raw_lexer()?;
        if token.kind() == TokenKind::EndOfFile {
            break;
        }
        let span = token.span();
        let offset = span.as_range().start;
        let mut line_start = 0;
        // Scan between starts, not between the prior end and current start:
        // earlier tokens may contain physical LFs.
        for (relative, &byte) in source[last_offset..offset].iter().enumerate() {
            if byte == b'\n' {
                line_start = last_offset + relative + 1;
                line += 1;
            }
        }
        if line_start != 0 || last_offset == 0 {
            indent = 0;
            for &byte in &source[line_start..offset] {
                match byte {
                    b' ' => indent = indent.wrapping_add(1),
                    b'\t' => indent = indent.wrapping_add(8),
                    _ => break,
                }
            }
        }
        let mut flags = 0;
        if token.start_of_line() {
            flags |= STARTS_PREPROCESSOR_LINE;
        }
        if token.needs_cleaning() || token.has_universal_character_name() {
            flags |= NEEDS_CLEANING;
        }
        // Lex.cpp narrows its unsigned accumulator to Token::Indent (uint8_t).
        output.push(StoredToken::raw(
            token.kind(),
            span,
            index,
            line,
            indent.to_le_bytes()[0],
            flags,
        ));
        index += 1;
        last_offset = offset;
    }
    Ok(output.finish(storage, None, *options))
}

/// Converts a raw token stream to clangd's cooked form.
///
/// Uses the options saved by the original lex. Removes escaped newlines and
/// converts trigraphs in marked spellings, decodes universal character names
/// in identifiers, and classifies keywords and operator aliases. It does not
/// unescape or evaluate literals, expand macros, or remove comments.
///
/// `>>` splits into two `>` tokens even in C mode; `<<` and `>>=` do not split.
/// The two parts share the original source span and raw index. Use the raw
/// stream if you need `>>` to remain a single token.
///
/// The result shares source storage and does not borrow the input stream.
/// A cooked stream cannot be passed to `cook` again.
pub fn cook<'source>(input: &TokenStream<'source, Raw>) -> TokenStream<'source, Cooked> {
    let options = input.options;
    let mut cleaned = CleanedSpellings::default();
    let identifiers = IdentifierTable::new(&options);
    let mut output = StreamBuilder::new();
    let mut translated = Vec::new();
    let mut expanded = Vec::new();
    for token in input {
        let mut stored = token.stored();
        let mut text = token.text();
        if token.needs_cleaning() {
            let Spelling::Source { mut start, end } = stored.spelling else {
                unreachable!("raw tokens refer to original source bytes");
            };
            translated.clear();
            while start < end {
                let (byte, width) = get_char_and_size_no_warn(input.source(), start, &options);
                translated.push(byte);
                start += width;
            }
            text = &translated;
            if stored.kind == TokenKind::RawIdentifier {
                expanded.clear();
                expand_ucns(text, &mut expanded);
                text = &expanded;
            }
            stored.spelling = cleaned.store(text);
            stored.flags &= !NEEDS_CLEANING;
        }
        if stored.kind == TokenKind::RawIdentifier {
            stored.kind = identifiers.kind(text);
        } else if stored.kind == TokenKind::GreaterGreater {
            let (left, right) = stored.spelling.split_greater_greater();
            stored.kind = TokenKind::Greater;
            stored.spelling = left;
            output.push(stored);
            stored.spelling = right;
        }
        output.push(stored);
    }
    output.finish(input.source.clone(), cleaned.finish(), options)
}

/// Returns the same stage without comment tokens, sharing spelling storage.
///
/// Kept tokens receive indices in the new stream; their original indices,
/// spans and line flags are unchanged. The result shares source and
/// spelling storage and does not borrow the input stream. This does not
/// remove the original comment bytes from [`TokenStream::source`].
pub fn strip_comments<'source, Stage>(
    input: &TokenStream<'source, Stage>,
) -> TokenStream<'source, Stage> {
    let mut output = StreamBuilder::new();
    for token in input {
        if token.kind() != TokenKind::Comment {
            output.push(token.stored());
        }
    }
    output.finish(input.source.clone(), input.cleaned.clone(), input.options)
}

#[derive(Default)]
struct CleanedSpellings {
    bytes: Vec<u8>,
    active: Option<Slab>,
    next_id: usize,
    normal_slabs: usize,
}

struct Slab {
    id: usize,
    used: usize,
    capacity: u64,
}

impl CleanedSpellings {
    fn store(&mut self, text: &[u8]) -> Spelling {
        if text.is_empty() {
            // StringRef::copy returns a null StringRef without allocating.
            return Spelling::Empty;
        }
        let (slab, offset) = self.allocate(text.len());
        let start = self.bytes.len();
        self.bytes.extend_from_slice(text);
        Spelling::Cleaned {
            start,
            end: self.bytes.len(),
            slab,
            offset,
        }
    }

    fn allocate(&mut self, size: usize) -> (usize, usize) {
        // StringRef::copy requests char alignment. LLVM's normal allocator
        // rounds the consumed size to MinAlign (8 on x64). Keep that logical
        // allocation separately from the packed bytes used for actual reads.
        const SLAB_SIZE: usize = 4096;
        let padded = size.next_multiple_of(8);
        if let Some(slab) = &mut self.active {
            let next = slab.used + padded;
            // Allocate uses AllocEndPtr < EndSentinel, with the sentinel
            // one byte past the end of the slab.
            if u64::try_from(next).is_ok_and(|next| next <= slab.capacity) {
                let offset = slab.used;
                slab.used = next;
                return (slab.id, offset);
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        if padded > SLAB_SIZE {
            // AllocateSlow's custom-size slab does not replace the active slab.
            return (id, 0);
        }
        let capacity = 4096u64 << (self.normal_slabs / 128).min(30);
        self.normal_slabs += 1;
        self.active = Some(Slab {
            id,
            used: padded,
            capacity,
        });
        (id, 0)
    }

    fn finish(self) -> Option<Arc<Vec<u8>>> {
        (!self.bytes.is_empty()).then(|| Arc::new(self.bytes))
    }
}
