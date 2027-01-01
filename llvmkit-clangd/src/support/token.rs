use super::super::clang::basic::lang_standards::StandardFeature;
use super::super::{CppStandard, Language, LanguageFeature, LanguageOptions, Span, TokenKind};
use std::fmt;
use std::io::{self, Write};
use std::iter::FusedIterator;
use std::marker::PhantomData;
use std::ops::Range;
use std::sync::Arc;

impl LanguageOptions {
    /// Builds the options that clangd's `genericLangOpts` uses for `language`.
    ///
    /// Select a language and standard with [`Language`], then use
    /// [`Self::set_feature`] for independent overrides. `Default` selects
    /// GNU C++17.
    pub fn new(language: Language) -> Self {
        let mut options = Self::language_defaults(language);
        if options.standard(StandardFeature::Cpp) {
            options.set_feature(LanguageFeature::CppOperatorNames, true);
        }
        if options.standard(StandardFeature::Cpp20) {
            options.set_feature(LanguageFeature::Coroutines, true);
        }
        if options.standard(StandardFeature::Cpp) {
            options.set_feature(LanguageFeature::MicrosoftExtensions, true);
        }
        options.set_feature(LanguageFeature::DeclspecKeyword, true);
        options.set_feature(LanguageFeature::WideCharacter, true);
        options
    }
}

impl Default for LanguageOptions {
    fn default() -> Self {
        Self::new(Language::Cpp(CppStandard::Unspecified))
    }
}

/// Unclassified tokens with their original source spellings.
///
/// Produced by [`crate::lex`], [`crate::lex_owned`] and [`crate::lex_reader`].
/// Pass a raw stream to [`crate::cook`] to classify and clean it.
pub enum Raw {}

/// Tokens after clangd's identifier lookup, cleaning and token splitting.
///
/// Produced by [`crate::cook`]. Comments remain unless removed with
/// [`crate::strip_comments`].
pub enum Cooked {}

pub(super) const STARTS_PREPROCESSOR_LINE: u8 = 0x01;
pub(super) const NEEDS_CLEANING: u8 = 0x02;

#[derive(Clone)]
pub(super) enum Source<'source> {
    Borrowed(&'source [u8]),
    Owned(Arc<Vec<u8>>),
}

impl AsRef<[u8]> for Source<'_> {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Borrowed(source) => source,
            Self::Owned(source) => source,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Spelling {
    Empty,
    Source {
        start: usize,
        end: usize,
    },
    Cleaned {
        start: usize,
        end: usize,
        slab: usize,
        offset: usize,
    },
}

impl Spelling {
    fn text<'stream>(self, view: View<'stream>) -> &'stream [u8] {
        match self {
            Self::Empty => &[],
            Self::Source { start, end } => &view.source[start..end],
            Self::Cleaned { start, end, .. } => &view.cleaned[start..end],
        }
    }

    fn precedes(self, next: Self) -> bool {
        match (self, next) {
            (Self::Empty, Self::Empty) => true,
            (Self::Source { end, .. }, Self::Source { start, .. }) => end == start,
            (
                Self::Cleaned {
                    start,
                    end,
                    slab,
                    offset,
                },
                Self::Cleaned {
                    slab: next_slab,
                    offset: next_offset,
                    ..
                },
            ) => slab == next_slab && offset + (end - start) == next_offset,
            _ => false,
        }
    }

    pub(super) fn split_greater_greater(self) -> (Self, Self) {
        match self {
            Self::Source { start, end } => (
                Self::Source {
                    start,
                    end: start + 1,
                },
                Self::Source {
                    start: start + 1,
                    end,
                },
            ),
            Self::Cleaned {
                start,
                end,
                slab,
                offset,
            } => (
                Self::Cleaned {
                    start,
                    end: start + 1,
                    slab,
                    offset,
                },
                Self::Cleaned {
                    start: start + 1,
                    end,
                    slab,
                    offset: offset + 1,
                },
            ),
            Self::Empty => unreachable!("a greatergreater token has two spelling bytes"),
        }
    }
}

#[derive(Clone, Copy)]
struct Origin {
    span: Span,
    index: u32,
}

#[derive(Clone, Copy)]
pub(super) struct StoredToken {
    pub(super) spelling: Spelling,
    pub(super) kind: TokenKind,
    pub(super) line: u32,
    pub(super) indent: u8,
    pub(super) flags: u8,
    origin: Option<Origin>,
}

impl StoredToken {
    pub(super) fn raw(
        kind: TokenKind,
        span: Span,
        index: u32,
        line: u32,
        indent: u8,
        flags: u8,
    ) -> Self {
        let Range { start, end } = span.as_range();
        Self {
            spelling: Spelling::Source { start, end },
            kind,
            line,
            indent,
            flags,
            origin: Some(Origin { span, index }),
        }
    }

    fn sentinel(line: u32) -> Self {
        Self {
            spelling: Spelling::Empty,
            kind: TokenKind::EndOfFile,
            line,
            indent: 0,
            flags: 0,
            origin: None,
        }
    }
}

/// A token sequence with the source bytes and their lexical provenance.
///
/// A [`Raw`] stream exposes source spellings. A [`Cooked`] stream exposes
/// classified kinds and cleaned spellings without modifying the input.
/// [`Self::source`] returns the original bytes at either stage.
///
/// Iterate over `&stream` or use [`Self::tokens`], [`Self::token`] and
/// [`Self::range`] to access tokens without including EOF sentinels. An EOF
/// is reachable through token navigation, or through [`Self::front`] when
/// the stream is empty.
///
/// `Display` prints an escaped debug table. Use [`Self::print`] for a
/// whitespace-normalized token listing, not a byte-for-byte source rewrite.
pub struct TokenStream<'source, Stage> {
    pub(super) source: Source<'source>,
    pub(super) cleaned: Option<Arc<Vec<u8>>>,
    pub(super) options: LanguageOptions,
    records: Vec<StoredToken>,
    stage: PhantomData<fn() -> Stage>,
}

pub(super) struct StreamBuilder {
    records: Vec<StoredToken>,
}

impl StreamBuilder {
    pub(super) fn new() -> Self {
        Self {
            records: vec![StoredToken::sentinel(0)],
        }
    }

    pub(super) fn push(&mut self, token: StoredToken) {
        self.records.push(token);
    }

    pub(super) fn finish<'source, Stage>(
        mut self,
        source: Source<'source>,
        cleaned: Option<Arc<Vec<u8>>>,
        options: LanguageOptions,
    ) -> TokenStream<'source, Stage> {
        // TokenStream::finalize uses the previous stored line, including the
        // initial sentinel when filtering removes every real token.
        let line = self.records[self.records.len() - 1].line + 1;
        self.records.push(StoredToken::sentinel(line));
        TokenStream {
            source,
            cleaned,
            options,
            records: self.records,
            stage: PhantomData,
        }
    }
}

#[derive(Clone, Copy)]
struct View<'stream> {
    source: &'stream [u8],
    cleaned: &'stream [u8],
    records: &'stream [StoredToken],
}

impl<Stage> TokenStream<'_, Stage> {
    fn view(&self) -> View<'_> {
        View {
            source: self.source(),
            cleaned: self.cleaned.as_deref().map_or(&[], Vec::as_slice),
            records: &self.records,
        }
    }

    /// The original input, including bytes omitted from the token stream.
    pub fn source(&self) -> &[u8] {
        self.source.as_ref()
    }

    /// The number of real tokens, excluding the two sentinels.
    pub fn len(&self) -> usize {
        self.records.len() - 2
    }

    /// Returns whether there are no tokens other than the EOF sentinels.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Iterates over real tokens in stream order.
    pub fn tokens(&self) -> Tokens<'_> {
        Tokens {
            view: self.view(),
            positions: 1..self.records.len() - 1,
        }
    }

    /// Returns the token at a zero-based ordinal in this stream, excluding EOF.
    ///
    /// Returns `None` if `index >= self.len()`. This is a token ordinal, not
    /// a source byte offset or a [`Token::original_index`].
    pub fn token(&self, index: usize) -> Option<Token<'_>> {
        (index < self.len()).then(|| Token {
            view: self.view(),
            position: index + 1,
        })
    }

    /// The first token, or the end EOF sentinel for an empty stream.
    pub fn front(&self) -> Token<'_> {
        Token {
            view: self.view(),
            position: 1,
        }
    }

    /// A half-open range of real token ordinals.
    ///
    /// Valid empty ranges are allowed. Reversed or out-of-bounds ranges return `None`.
    pub fn range(&self, bounds: Range<usize>) -> Option<TokenRange<'_>> {
        if bounds.start > bounds.end || bounds.end > self.len() {
            return None;
        }
        let positions = bounds.start + 1..bounds.end + 1;
        Some(TokenRange {
            tokens: Tokens {
                view: self.view(),
                positions,
            },
        })
    }

    /// Writes current spelling bytes with normalized inter-token whitespace.
    ///
    /// Writes a space between nonadjacent spellings on the same recorded line.
    /// On a line change, writes one LF followed by the next token's stored
    /// indent. It omits the first token's leading indent and ends a nonempty
    /// stream with an LF. An empty stream writes nothing.
    ///
    /// This does not reproduce the original whitespace or guarantee a C
    /// source round-trip. To make a source-preserving edit, patch the byte
    /// ranges returned by [`Token::span`] in a mutable buffer instead.
    ///
    /// # Errors
    ///
    /// Propagates write failures. The writer may contain partial output.
    pub fn print<Writer: Write>(&self, output: &mut Writer) -> io::Result<()> {
        const SPACES: &[u8; 255] = &[b' '; 255];
        let mut previous: Option<StoredToken> = None;
        for token in self {
            let current = token.stored();
            if let Some(last) = previous {
                if current.line == last.line {
                    if !last.spelling.precedes(current.spelling) {
                        output.write_all(b" ")?;
                    }
                } else {
                    output.write_all(b"\n")?;
                    output.write_all(&SPACES[..usize::from(current.indent)])?;
                }
            }
            output.write_all(token.text())?;
            previous = Some(current);
        }
        if previous.is_some() {
            output.write_all(b"\n")?;
        }
        Ok(())
    }
}

/// A borrowing, double-ended iterator over real tokens in a stream or range.
///
/// Use `.rev()` to inspect tokens in reverse. The iterator retains the full
/// stream context, so a yielded token can navigate beyond the range.
#[derive(Clone)]
pub struct Tokens<'stream> {
    view: View<'stream>,
    positions: Range<usize>,
}

impl<'stream> Iterator for Tokens<'stream> {
    type Item = Token<'stream>;

    fn next(&mut self) -> Option<Self::Item> {
        self.positions.next().map(|position| Token {
            view: self.view,
            position,
        })
    }

    fn nth(&mut self, index: usize) -> Option<Self::Item> {
        self.positions.nth(index).map(|position| Token {
            view: self.view,
            position,
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.positions.size_hint()
    }
}

impl DoubleEndedIterator for Tokens<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.positions.next_back().map(|position| Token {
            view: self.view,
            position,
        })
    }

    fn nth_back(&mut self, index: usize) -> Option<Self::Item> {
        self.positions.nth_back(index).map(|position| Token {
            view: self.view,
            position,
        })
    }
}

impl ExactSizeIterator for Tokens<'_> {}
impl FusedIterator for Tokens<'_> {}

impl<'stream, Stage> IntoIterator for &'stream TokenStream<'_, Stage> {
    type Item = Token<'stream>;
    type IntoIter = Tokens<'stream>;

    fn into_iter(self) -> Self::IntoIter {
        self.tokens()
    }
}

/// A half-open view of token ordinals within a stream.
///
/// Create one with [`TokenStream::range`] and iterate over it by value.
/// Its tokens keep their stream ordinals and can navigate past the range
/// boundaries. `Display` formats the bounds as `[start,end)`.
pub struct TokenRange<'stream> {
    tokens: Tokens<'stream>,
}

impl TokenRange<'_> {
    /// Returns the number of tokens in the range.
    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    /// Returns whether the start and end bounds are equal.
    pub fn is_empty(&self) -> bool {
        self.tokens.positions.is_empty()
    }
}

impl<'stream> IntoIterator for TokenRange<'stream> {
    type Item = Token<'stream>;
    type IntoIter = Tokens<'stream>;

    fn into_iter(self) -> Self::IntoIter {
        self.tokens
    }
}

impl fmt::Display for TokenRange<'_> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Range { start, end } = self.tokens.positions;
        write!(output, "[{},{})", start - 1, end - 1)
    }
}

/// A copyable view of a token or EOF sentinel, borrowed from its stream.
///
/// Use [`Self::kind`] and [`Self::text`] for the current classified kind and
/// spelling. Use [`Self::span`] to find the original bytes in
/// [`TokenStream::source`], even if the spelling changed during cooking.
/// `Display` prints the kind, line, indent, escaped spelling and any flags.
#[derive(Clone, Copy)]
pub struct Token<'stream> {
    view: View<'stream>,
    position: usize,
}

impl<'stream> Token<'stream> {
    pub(super) fn stored(self) -> StoredToken {
        self.view.records[self.position]
    }

    /// The kind in the current stage; raw words have kind [`TokenKind::RawIdentifier`].
    pub fn kind(self) -> TokenKind {
        self.stored().kind
    }

    /// The current spelling bytes, which may not be valid UTF-8.
    ///
    /// This is borrowed from the stream and can differ from the bytes covered
    /// by [`Self::span`]. An EOF sentinel has empty text.
    pub fn text(self) -> &'stream [u8] {
        self.stored().spelling.text(self.view)
    }

    /// The original half-open byte range into [`TokenStream::source`].
    ///
    /// The range survives cleaning, filtering and splitting. The two cooked
    /// halves of `>>` share a span, so they are not independent edit ranges.
    /// Returns `None` for an EOF sentinel.
    pub fn span(self) -> Option<Span> {
        self.stored().origin.map(|origin| origin.span)
    }

    /// The zero-based original line containing the raw token's start, counting LF bytes.
    pub fn line(self) -> u32 {
        self.stored().line
    }

    /// The line's indentation, not this token's column. A tab adds eight;
    /// the width is stored modulo 256.
    pub fn indent(self) -> u8 {
        self.stored().indent
    }

    /// Whether this token starts a logical preprocessing line. A leading
    /// comment may carry this flag instead of the following `#`.
    pub fn starts_preprocessor_line(self) -> bool {
        self.stored().flags & STARTS_PREPROCESSOR_LINE != 0
    }

    /// Whether the raw spelling is marked for cleaning. Cooking clears this flag.
    pub fn needs_cleaning(self) -> bool {
        self.stored().flags & NEEDS_CLEANING != 0
    }

    /// The zero-based raw stream ordinal, or `None` for a sentinel.
    ///
    /// It is unchanged when a stream is filtered. Split parts share it.
    pub fn original_index(self) -> Option<u32> {
        self.stored().origin.map(|origin| origin.index)
    }

    /// The zero-based ordinal in the current stream.
    ///
    /// The start EOF sentinel has no ordinal. The end EOF sentinel returns
    /// `Some(stream.len())`, even though normal indexing cannot retrieve it.
    pub fn index(self) -> Option<usize> {
        self.position.checked_sub(1)
    }

    /// The previous token in the full stream, which may be the start EOF.
    /// Returns `None` when called on a sentinel.
    pub fn previous_token(self) -> Option<Self> {
        (self.kind() != TokenKind::EndOfFile).then(|| Self {
            position: self.position - 1,
            ..self
        })
    }

    /// The next token in the full stream, which may be the end EOF.
    /// Returns `None` when called on a sentinel.
    pub fn next_token(self) -> Option<Self> {
        (self.kind() != TokenKind::EndOfFile).then(|| Self {
            position: self.position + 1,
            ..self
        })
    }

    /// Like [`Self::next_token`], but skips comments.
    pub fn next_non_comment(self) -> Option<Self> {
        let mut token = self.next_token()?;
        while token.kind() == TokenKind::Comment {
            token = token.next_token()?;
        }
        Some(token)
    }
}

fn display_escaped(text: &[u8], output: &mut fmt::Formatter<'_>) -> fmt::Result {
    output.write_str("\"")?;
    for &byte in text {
        match byte {
            b'\\' => output.write_str("\\\\")?,
            b' '..=b'~' if byte != b'"' => write!(output, "{}", char::from(byte))?,
            _ => write!(output, "\\{byte:02X}")?,
        }
    }
    output.write_str("\"")
}

impl fmt::Display for Token<'_> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let token = self.stored();
        write!(
            output,
            "{} {}:{} ",
            token.kind.name(),
            token.line,
            token.indent
        )?;
        display_escaped(self.text(), output)?;
        if token.flags != 0 {
            write!(output, " flags={:x}", token.flags)?;
        }
        Ok(())
    }
}

impl<Stage> fmt::Display for TokenStream<'_, Stage> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("Index               Kind    Line  Text\n")?;
        for (index, token) in self.tokens().enumerate() {
            let stored = token.stored();
            write!(
                output,
                "{index:>5}:  {:>16} {:>4}:{:<2}  ",
                stored.kind.name(),
                stored.line,
                stored.indent
            )?;
            display_escaped(token.text(), output)?;
            if stored.flags != 0 {
                write!(output, "  flags={:x}", stored.flags)?;
            }
            output.write_str("\n")?;
        }
        Ok(())
    }
}

impl<Stage> fmt::Debug for TokenStream<'_, Stage> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, output)
    }
}
