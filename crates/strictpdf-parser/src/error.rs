use std::fmt;

use strictpdf_core::{BudgetKind, ByteSpan, DecodedSpan, ObjRef, WorkBudget};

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
    /// No longer produced: hexadecimal strings skip characters that are not
    /// digits and count them (`StringForm::Hex::non_hex`).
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
    /// The shared work budget ran out while parsing file structure.
    BudgetExhausted,
    /// The retained-bytes budget could not hold the file's inventory.
    RetainedBudgetExhausted,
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
    // Content streams (§7.8.2, §8.9.7).
    /// The content stream ends inside an inline image header.
    UnexpectedEnd,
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
    // Stream decoding (§7.4).
    InvalidFilter,
    InvalidDecodeParms,
    InvalidFlate,
    InvalidPredictor,
    // Cross-reference streams (§7.5.8).
    InvalidXrefStream,
    InvalidWidths,
    InvalidIndex,
    /// The decoded data does not hold exactly the rows `/W` and `/Index` imply.
    InvalidXrefStreamLength,
    /// The stream's own entry is missing or does not point at it.
    InvalidXrefStreamIdentity,
    // Object streams (§7.5.7).
    InvalidObjectStream,
    InvalidCompressedObject,
    // Revisions and the physical inventory (§7.5.6).
    /// A `/Prev` link that does not point to an earlier section.
    InvalidRevisionLink,
    /// Bytes between structures that are neither white space nor comments,
    /// or that no cross-reference entry accounts for.
    UnownedBytes,
    /// A structure overlaps another one.
    OverlappingStructure,
    // Defects ISO 19005 names (§6.1.4, §6.1.7.1) that stop the parse.
    /// The `xref` keyword is followed by white space that is not one EOL
    /// marker on its own line (`xref` then a space and an EOL, or the
    /// subsection header on the keyword's line).
    XrefKeywordEol,
    /// `endstream` follows the declared data after white space that does
    /// not end with an EOL marker.
    EndstreamEol,
    /// `endstream` exists, but not where `/Length` ends the data.
    StreamLength,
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
    /// Set when the problem lies in decoded stream data. `offset` and
    /// `enclosing` then point at the stream object in the file, and this
    /// gives the position inside the decoded bytes (an empty span).
    pub decoded: Option<DecodedSpan>,
    allocation_failure: bool,
}

impl SyntaxError {
    pub(crate) fn new(kind: SyntaxErrorKind, offset: usize, detail: &'static str) -> Self {
        Self {
            kind,
            offset,
            detail,
            enclosing: None,
            decoded: None,
            allocation_failure: false,
        }
    }

    /// Charges `amount` of work. When the budget cannot cover it, spends
    /// what is left (the work was done) and fails with
    /// [`SyntaxErrorKind::BudgetExhausted`] at `offset`.
    pub(crate) fn charge(
        budget: &mut WorkBudget,
        amount: usize,
        offset: usize,
    ) -> Result<(), Self> {
        let amount = u64::try_from(amount).unwrap_or(u64::MAX);
        if budget.charge(BudgetKind::Work, amount).is_ok() {
            return Ok(());
        }
        Err(Self::exhausted(budget, offset))
    }

    /// Spends what is left of the work budget and returns
    /// [`SyntaxErrorKind::BudgetExhausted`] at `offset`.
    pub(crate) fn exhausted(budget: &mut WorkBudget, offset: usize) -> Self {
        let left = budget.remaining(BudgetKind::Work);
        let _ = budget.charge(BudgetKind::Work, left);
        Self::new(
            SyntaxErrorKind::BudgetExhausted,
            offset,
            "work budget exhausted while parsing file structure",
        )
    }

    pub(crate) fn allocation(offset: usize, detail: &'static str) -> Self {
        Self {
            allocation_failure: true,
            ..Self::new(SyntaxErrorKind::ResourceLimit, offset, detail)
        }
    }

    /// True when the problem is a limit, an unsupported feature or bytes the
    /// parser cannot account for, rather than proven invalid syntax: the
    /// file's validity is then unknown, not refuted.
    pub fn is_inconclusive(&self) -> bool {
        matches!(
            self.kind,
            SyntaxErrorKind::ResourceLimit
                | SyntaxErrorKind::BudgetExhausted
                | SyntaxErrorKind::RetainedBudgetExhausted
                | SyntaxErrorKind::NestingLimit
                | SyntaxErrorKind::UnsupportedSyntax
                | SyntaxErrorKind::UnownedBytes
        )
    }

    /// True when the error came from a failed allocation rather than the input.
    pub fn is_allocation_failure(&self) -> bool {
        self.allocation_failure
    }

    /// Moves a problem found in decoded data of `stream` (which starts at
    /// `object_offset` in the file) into file coordinates.
    pub(crate) fn in_decoded(mut self, stream: ObjRef, object_offset: usize) -> Self {
        if self.decoded.is_none() {
            self.decoded = Some(DecodedSpan {
                stream,
                span: ByteSpan {
                    start: self.offset,
                    end: self.offset,
                },
            });
            self.offset = object_offset;
            self.enclosing = None;
        }
        self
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
        )?;
        if let Some(decoded) = self.decoded {
            write!(
                f,
                " (decoded byte {} of stream {})",
                decoded.span.start, decoded.stream
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for SyntaxError {}
