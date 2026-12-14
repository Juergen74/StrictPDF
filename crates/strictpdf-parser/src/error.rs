use std::fmt;

use strictpdf_core::ByteSpan;

/// What kind of syntax problem was found.
///
/// The list grows with the parser; variants are added, never repurposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SyntaxErrorKind {
    InvalidToken,
    InvalidNameEscape,
    InvalidNumber,
    UnterminatedString,
    InvalidHexString,
    UnterminatedArray,
    UnterminatedDictionary,
    InvalidDictionaryKey,
    MissingDictionaryValue,
    InvalidReference,
    /// Container or string nesting deeper than the configured limit.
    NestingLimit,
    /// A configured size or count limit, or an allocation failure.
    ResourceLimit,
    /// Valid PDF that this parser stage does not accept (for example a
    /// structural keyword inside a plain object, or a number out of range).
    UnsupportedSyntax,
    InvalidOffset,
    // File structure (ISO 32000-1 §7.5).
    InvalidHeader,
    UnsupportedVersion,
    InvalidObjectNumber,
    InvalidGeneration,
    MissingObj,
    MissingBody,
    MissingEndobj,
    TrailingToken,
    /// Adjacent tokens that must be separated by white space are not.
    InvalidBoundary,
    InvalidStream,
    /// The `stream` keyword is not followed by LF or CRLF.
    InvalidStreamEol,
    /// The stream data boundary cannot be established from `/Length`.
    StreamBoundary,
    MissingEndstream,
    /// The stream dictionary has an `/F` key: its data lives in another file.
    ExternalStream,
    // Cross-reference tables and file trailer (§7.5.4, §7.5.5).
    MissingStartxref,
    InvalidStartxref,
    InvalidEof,
    MissingXref,
    InvalidSubsection,
    InvalidXrefRange,
    OverlappingSubsections,
    InvalidXrefEntry,
    InvalidFreeEntry,
    InvalidInUseEntry,
    InvalidObjectOffset,
    TruncatedXref,
    MissingTrailer,
    InvalidTrailer,
    DuplicateTrailerKey,
    InvalidRoot,
    InvalidSize,
    ObjectNumberMismatch,
    GenerationMismatch,
}

/// A syntax problem at a byte offset. Never a partial result: a parse either
/// succeeds completely or returns exactly one error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    pub kind: SyntaxErrorKind,
    /// Offset in the input where the problem was detected.
    pub offset: usize,
    pub detail: &'static str,
    /// The innermost array or dictionary that contained the problem, if any.
    pub enclosing: Option<ByteSpan>,
    allocation_failure: bool,
}

impl SyntaxError {
    pub(crate) fn new(kind: SyntaxErrorKind, offset: usize, detail: &'static str) -> Self {
        Self {
            kind,
            offset,
            detail,
            enclosing: None,
            allocation_failure: false,
        }
    }

    pub(crate) fn allocation(offset: usize, detail: &'static str) -> Self {
        Self {
            allocation_failure: true,
            ..Self::new(SyntaxErrorKind::ResourceLimit, offset, detail)
        }
    }

    /// True when the error came from a failed allocation rather than the input.
    pub fn is_allocation_failure(&self) -> bool {
        self.allocation_failure
    }

    /// Records the innermost enclosing container; outer containers do not
    /// overwrite it.
    pub(crate) fn in_container(mut self, start: usize, end: usize) -> Self {
        if self.enclosing.is_none() {
            let end = end.max(self.offset).max(start);
            self.enclosing = ByteSpan::new(start, end);
        }
        self
    }
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} at byte {}: {}",
            self.kind, self.offset, self.detail
        )
    }
}

impl std::error::Error for SyntaxError {}
