//! File header and indirect objects, streams included (ISO 32000-1 §7.3.8,
//! §7.3.10, §7.5.2).
//!
//! Strict: an object is accepted only when every boundary is proven from the
//! bytes. Nothing is guessed, skipped or repaired.

use strictpdf_core::{ByteSpan, ObjRef};

use crate::error::{SyntaxError, SyntaxErrorKind as Kind};
use crate::lexer::{Token, TokenKind, is_regular, is_whitespace};
use crate::{Parser, StructureLimits, Value, ValueKind};

/// The `%PDF-x.y` header line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub major: u8,
    pub minor: u8,
    /// The 8 bytes `%PDF-x.y`.
    pub span: ByteSpan,
}

/// Parses the header, which must start at byte 0 and end its line.
/// PDF 1.0–1.7 and 2.0 are accepted.
pub fn parse_header(input: &[u8]) -> Result<Header, SyntaxError> {
    let Some(head) = input.get(..8) else {
        return Err(SyntaxError::new(
            Kind::InvalidHeader,
            input.len(),
            "missing or truncated PDF header",
        ));
    };
    let [b'%', b'P', b'D', b'F', b'-', major, b'.', minor] = *head else {
        return Err(SyntaxError::new(
            Kind::InvalidHeader,
            0,
            "invalid PDF header syntax or placement",
        ));
    };
    if !major.is_ascii_digit() || !minor.is_ascii_digit() {
        return Err(SyntaxError::new(
            Kind::InvalidHeader,
            0,
            "invalid PDF header syntax or placement",
        ));
    }
    if !matches!(input.get(8), Some(b'\r' | b'\n')) {
        return Err(SyntaxError::new(
            Kind::InvalidHeader,
            8,
            "header line is not terminated",
        ));
    }
    let (major, minor) = (major - b'0', minor - b'0');
    if !((major == 1 && minor <= 7) || (major == 2 && minor == 0)) {
        return Err(SyntaxError::new(
            Kind::UnsupportedVersion,
            5,
            "unsupported PDF version",
        ));
    }
    Ok(Header {
        major,
        minor,
        span: ByteSpan { start: 0, end: 8 },
    })
}

/// A complete indirect object: `n g obj … endobj`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndirectObject {
    pub id: ObjRef,
    /// From the object number to the end of `endobj`.
    pub span: ByteSpan,
    /// `n g obj`.
    pub header: ByteSpan,
    pub body: Value,
    /// The body value, or for streams the dictionary through `endstream`.
    pub body_span: ByteSpan,
    /// The `endobj` keyword.
    pub ending: ByteSpan,
    pub stream: Option<Stream>,
}

impl IndirectObject {
    /// The bytes parsing it read: the whole object except stream data,
    /// which is skipped by its `/Length`, not read.
    pub fn parsed_bytes(&self) -> usize {
        self.span.len() - self.stream.as_ref().map_or(0, |s| s.data.len())
    }
}

/// Physical facts about a stream. The data is not decoded here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    pub dictionary: ByteSpan,
    /// The `stream` keyword.
    pub keyword: ByteSpan,
    pub length: u64,
    /// The `/Length` value as written (`12` or `44 0 R`).
    pub length_span: ByteSpan,
    /// Set when `/Length` was an indirect reference resolved by the caller.
    pub indirect_length: Option<IndirectLength>,
    /// The raw (encoded) stream data.
    pub data: ByteSpan,
    /// The `endstream` keyword.
    pub endstream: ByteSpan,
    /// The `/F` key, when the stream's data is in an external file
    /// (§7.3.8.2). The bytes in this file are then not the stream's data.
    pub external: Option<ByteSpan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndirectLength {
    pub target: ObjRef,
    /// Where the integer value of the target object was read.
    pub value_span: ByteSpan,
}

/// Result of parsing an indirect object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectParse {
    Complete(IndirectObject),
    /// A stream whose `/Length` is an indirect reference the caller could not
    /// resolve. Everything up to the start of the data is established.
    NeedsLength {
        id: ObjRef,
        header: ByteSpan,
        body: Value,
        keyword: ByteSpan,
        data_start: usize,
        length_span: ByteSpan,
        length_target: ObjRef,
    },
}

/// Parses the indirect object starting exactly at `offset`. Indirect stream
/// lengths are not resolved; see [`parse_indirect_object_with_length`].
pub fn parse_indirect_object(
    input: &[u8],
    offset: usize,
    limits: StructureLimits,
) -> Result<ObjectParse, SyntaxError> {
    parse_indirect_object_with_length(input, offset, limits, |_| None)
}

/// As [`parse_indirect_object`], with a callback that resolves an indirect
/// `/Length` to its value and the span where the value was read.
pub fn parse_indirect_object_with_length(
    input: &[u8],
    offset: usize,
    limits: StructureLimits,
    resolve_length: impl FnMut(ObjRef) -> Option<(u64, ByteSpan)>,
) -> Result<ObjectParse, SyntaxError> {
    let mut parser = Parser::over_file(input, limits.object);
    parse_at(&mut parser, input, offset, limits, resolve_length)
}

/// As [`parse_indirect_object`], and how far a failed parse read: the
/// furthest of the parser's position and the error's offset, so a malformed
/// token that reports its start still counts the bytes scanned.
pub(crate) fn parse_indirect_object_reading(
    input: &[u8],
    offset: usize,
    limits: StructureLimits,
) -> (Result<ObjectParse, SyntaxError>, usize) {
    let mut parser = Parser::over_file(input, limits.object);
    let result = parse_at(&mut parser, input, offset, limits, |_| None);
    let read = match &result {
        Ok(ObjectParse::Complete(object)) => object.parsed_bytes(),
        Ok(ObjectParse::NeedsLength { data_start, .. }) => data_start.saturating_sub(offset),
        Err(error) => parser
            .position()
            .max(error.offset.saturating_add(1))
            .saturating_sub(offset),
    };
    (result, read)
}

fn parse_at(
    parser: &mut Parser<'_>,
    input: &[u8],
    offset: usize,
    limits: StructureLimits,
    mut resolve_length: impl FnMut(ObjRef) -> Option<(u64, ByteSpan)>,
) -> Result<ObjectParse, SyntaxError> {
    if offset >= input.len() {
        return Err(SyntaxError::new(
            Kind::InvalidOffset,
            offset,
            "object offset outside input",
        ));
    }
    if offset > 0 && input.get(offset - 1).copied().is_some_and(is_regular) {
        return Err(SyntaxError::new(
            Kind::InvalidOffset,
            offset,
            "offset begins inside a regular token",
        ));
    }
    parser.seek(offset)?;

    let first = required(
        parser,
        Kind::InvalidObjectNumber,
        offset,
        "missing object number",
    )
    .map_err(|e| rekind(e, Kind::InvalidNumber, Kind::InvalidObjectNumber))?;
    if first.span.start != offset {
        return Err(SyntaxError::new(
            Kind::InvalidOffset,
            offset,
            "offset must point to the first byte of the object number",
        ));
    }
    let first_end = first.span.end;
    let num = structural_integer(&first, Kind::InvalidObjectNumber, true)?;
    if num > u64::from(limits.object_number) {
        return Err(SyntaxError::new(
            Kind::ResourceLimit,
            first.span.start,
            "configured object number limit exceeded",
        ));
    }

    let second = required(
        parser,
        Kind::InvalidGeneration,
        first_end,
        "missing generation number",
    )
    .map_err(|e| rekind(e, Kind::InvalidNumber, Kind::InvalidGeneration))?;
    if second.span.start == first_end {
        return Err(SyntaxError::new(
            Kind::InvalidBoundary,
            first_end,
            "object numbers require separation",
        ));
    }
    let second_end = second.span.end;
    let generation = structural_integer(&second, Kind::InvalidGeneration, false)?;
    if generation > u64::from(limits.generation) {
        return Err(SyntaxError::new(
            Kind::ResourceLimit,
            second.span.start,
            "configured generation limit exceeded",
        ));
    }
    // Both fit: the limits are at most u32::MAX and u16::MAX.
    let id = ObjRef::new(num as u32, generation as u16);

    let obj = required(parser, Kind::MissingObj, second_end, "missing obj keyword")?;
    if obj.span.start == second_end || !is_keyword(&obj, b"obj") {
        return Err(SyntaxError::new(
            Kind::MissingObj,
            obj.span.start,
            "expected separated obj keyword",
        ));
    }
    let header = span(offset, obj.span.end);

    let body_token = required(
        parser,
        Kind::MissingBody,
        obj.span.end,
        "missing object body",
    )?;
    if is_keyword(&body_token, b"endobj") {
        return Err(SyntaxError::new(
            Kind::MissingBody,
            body_token.span.start,
            "missing object body",
        ));
    }
    let body = parser.parse_token(body_token)?;
    let next = required(
        parser,
        Kind::MissingEndobj,
        body.span.end,
        "missing endobj keyword",
    )?;

    let (stream, ending) = if is_keyword(&next, b"stream") {
        let stream = match parse_stream(input, &body, &next, limits, &mut resolve_length)? {
            StreamParse::Complete(stream) => stream,
            StreamParse::NeedsLength {
                data_start,
                length_span,
                target,
            } => {
                if data_start - offset > limits.object_bytes {
                    return Err(SyntaxError::new(
                        Kind::ResourceLimit,
                        offset,
                        "indirect object size limit exceeded",
                    ));
                }
                return Ok(ObjectParse::NeedsLength {
                    id,
                    header,
                    body,
                    keyword: next.span,
                    data_start,
                    length_span,
                    length_target: target,
                });
            }
        };
        // §7.3.8.1: only white space may separate endstream and endobj.
        let mut end_pos = stream.endstream.end;
        while input.get(end_pos).copied().is_some_and(is_whitespace) {
            end_pos += 1;
        }
        parser.seek(end_pos)?;
        let end = required(
            parser,
            Kind::MissingEndobj,
            end_pos,
            "missing endobj after stream",
        )?;
        if end.span.start != end_pos || !is_keyword(&end, b"endobj") {
            return Err(SyntaxError::new(
                Kind::MissingEndobj,
                end_pos,
                "expected endobj after stream",
            ));
        }
        (Some(stream), end.span)
    } else if is_keyword(&next, b"endobj") {
        (None, next.span)
    } else {
        return Err(SyntaxError::new(
            Kind::TrailingToken,
            next.span.start,
            "unexpected token after object body",
        ));
    };
    if ending.end - offset > limits.object_bytes {
        return Err(SyntaxError::new(
            Kind::ResourceLimit,
            offset,
            "indirect object size limit exceeded",
        ));
    }
    let body_end = stream.as_ref().map_or(body.span.end, |s| s.endstream.end);
    Ok(ObjectParse::Complete(IndirectObject {
        id,
        span: span(offset, ending.end),
        header,
        body_span: span(body.span.start, body_end),
        body,
        ending,
        stream,
    }))
}

enum StreamParse {
    Complete(Stream),
    NeedsLength {
        data_start: usize,
        length_span: ByteSpan,
        target: ObjRef,
    },
}

fn parse_stream(
    input: &[u8],
    body: &Value,
    keyword: &Token,
    limits: StructureLimits,
    resolve_length: &mut impl FnMut(ObjRef) -> Option<(u64, ByteSpan)>,
) -> Result<StreamParse, SyntaxError> {
    let Some(dictionary) = body.as_dictionary() else {
        return Err(SyntaxError::new(
            Kind::InvalidStream,
            keyword.span.start,
            "stream requires a dictionary body",
        ));
    };
    // §7.3.8.1: `stream` is followed by CRLF or LF, not CR alone.
    let rest = input.get(keyword.span.end..).unwrap_or_default();
    let start = if rest.starts_with(b"\r\n") {
        keyword.span.end + 2
    } else if rest.starts_with(b"\n") {
        keyword.span.end + 1
    } else {
        return Err(SyntaxError::new(
            Kind::InvalidStreamEol,
            keyword.span.end,
            "stream keyword requires LF or CRLF",
        ));
    };
    // §7.3.8.2: with `/F` the data lives in another file and the bytes
    // here are ignored by readers, but `/Length` still delimits them.
    let external = dictionary
        .iter()
        .find(|entry| entry.key == b"F")
        .map(|entry| entry.key_span);
    let mut lengths = dictionary.iter().filter(|entry| entry.key == b"Length");
    let Some(length) = lengths.next() else {
        return Err(SyntaxError::new(
            Kind::StreamBoundary,
            body.span.start,
            "stream length is missing",
        ));
    };
    if lengths.next().is_some() {
        return Err(SyntaxError::new(
            Kind::StreamBoundary,
            length.key_span.start,
            "duplicate stream lengths cannot establish a boundary",
        ));
    }
    let mut indirect_length = None;
    let count = match &length.value.kind {
        ValueKind::Reference(target) => {
            let Some((count, value_span)) = resolve_length(*target) else {
                return Ok(StreamParse::NeedsLength {
                    data_start: start,
                    length_span: length.value.span,
                    target: *target,
                });
            };
            indirect_length = Some(IndirectLength {
                target: *target,
                value_span,
            });
            count
        }
        ValueKind::Integer(number) => unsigned(number.spelling()).map_err(|overflow| {
            let kind = if overflow {
                Kind::ResourceLimit
            } else {
                Kind::InvalidStream
            };
            SyntaxError::new(kind, length.value.span.start, "invalid stream length")
        })?,
        _ => {
            return Err(SyntaxError::new(
                Kind::InvalidStream,
                length.value.span.start,
                "stream length must be an integer",
            ));
        }
    };
    let count_usize = usize::try_from(count)
        .ok()
        .filter(|count| *count <= limits.stream_bytes)
        .ok_or_else(|| {
            SyntaxError::new(
                Kind::ResourceLimit,
                length.value.span.start,
                "stream size limit exceeded",
            )
        })?;
    let end = start
        .checked_add(count_usize)
        .filter(|end| *end <= input.len())
        .ok_or_else(|| {
            SyntaxError::new(
                Kind::StreamBoundary,
                start,
                "declared stream length exceeds input",
            )
        })?;
    // §7.3.8.1: an EOL may precede `endstream`.
    let after = input.get(end..).unwrap_or_default();
    let marker = if after.starts_with(b"\r\n") {
        end + 2
    } else if matches!(after.first(), Some(b'\r' | b'\n')) {
        end + 1
    } else {
        end
    };
    let marker_end = marker + 9;
    let found = input.get(marker..marker_end) == Some(b"endstream".as_slice());
    if !found || input.get(marker_end).is_some_and(|b| !is_whitespace(*b)) {
        return Err(misplaced_endstream(input, start, end, marker, limits));
    }
    Ok(StreamParse::Complete(Stream {
        dictionary: body.span,
        keyword: keyword.span,
        length: count,
        length_span: length.value.span,
        indirect_length,
        data: span(start, end),
        endstream: span(marker, marker_end),
        external,
    }))
}

/// The problem when `endstream` is not where `/Length` puts it: white
/// space other than one EOL marker before it (§6.1.7.1 of ISO 19005 names
/// both the EOL and the length), an `endstream` elsewhere in the object, or
/// none at all.
fn misplaced_endstream(
    input: &[u8],
    start: usize,
    end: usize,
    marker: usize,
    limits: StructureLimits,
) -> SyntaxError {
    const KEYWORD: &[u8] = b"endstream";
    let keyword_at = |at: usize| {
        input
            .get(at..)
            .is_some_and(|rest| rest.starts_with(KEYWORD))
            && input
                .get(at + KEYWORD.len())
                .is_none_or(|b| is_whitespace(*b))
    };
    let after = input.get(end..).unwrap_or_default();
    let gap = after.iter().take_while(|b| is_whitespace(**b)).count();
    if gap > 0 && keyword_at(end + gap) {
        let before = after.get(gap - 1).copied();
        return if matches!(before, Some(b'\r' | b'\n')) {
            SyntaxError::new(
                Kind::StreamLength,
                end,
                "endstream follows more than one EOL marker after the declared data",
            )
        } else {
            SyntaxError::new(
                Kind::EndstreamEol,
                end + gap,
                "endstream follows white space that does not end with an EOL marker",
            )
        };
    }
    // Only this object's bytes are searched: up to its `endobj`.
    let limit = start.saturating_add(limits.stream_bytes).min(input.len());
    let window = input.get(start..limit).unwrap_or_default();
    let object_end = find(window, b"endobj").unwrap_or(window.len());
    let elsewhere = window
        .get(..object_end)
        .unwrap_or_default()
        .windows(KEYWORD.len())
        .enumerate()
        .any(|(at, w)| w == KEYWORD && keyword_at(start + at));
    if elsewhere {
        return SyntaxError::new(
            Kind::StreamLength,
            start,
            "Length does not end the stream data at endstream",
        );
    }
    SyntaxError::new(
        Kind::MissingEndstream,
        marker.min(input.len()),
        "endstream is absent at the declared boundary",
    )
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn span(start: usize, end: usize) -> ByteSpan {
    ByteSpan::new(start, end).unwrap_or(ByteSpan { start, end: start })
}

fn required(
    parser: &mut Parser<'_>,
    kind: Kind,
    offset: usize,
    detail: &'static str,
) -> Result<Token, SyntaxError> {
    parser
        .next_token()?
        .ok_or_else(|| SyntaxError::new(kind, offset, detail))
}

fn rekind(mut error: SyntaxError, from: Kind, to: Kind) -> SyntaxError {
    if error.kind == from {
        error.kind = to;
    }
    error
}

pub(crate) fn is_keyword(token: &Token, word: &[u8]) -> bool {
    matches!(&token.kind, TokenKind::Keyword(bytes) if bytes == word)
}

/// Unsigned decimal value of an integer spelling. `Err(true)` on overflow,
/// `Err(false)` when negative.
pub(crate) fn unsigned(spelling: &[u8]) -> Result<u64, bool> {
    let negative = spelling.first() == Some(&b'-');
    let digits = spelling
        .strip_prefix(b"+")
        .or_else(|| spelling.strip_prefix(b"-"))
        .unwrap_or(spelling);
    let mut value = 0u64;
    for &digit in digits {
        value = value
            .checked_mul(10)
            .and_then(|n| n.checked_add(u64::from(digit.wrapping_sub(b'0'))))
            .ok_or(true)?;
    }
    if negative && value != 0 {
        return Err(false);
    }
    Ok(value)
}

/// An object or generation number token.
fn structural_integer(token: &Token, kind: Kind, positive: bool) -> Result<u64, SyntaxError> {
    let TokenKind::Integer(spelling) = &token.kind else {
        return Err(SyntaxError::new(kind, token.span.start, "expected integer"));
    };
    let value = unsigned(spelling).map_err(|overflow| {
        let detail = if overflow {
            "integer overflows supported range"
        } else {
            "integer is outside the permitted range"
        };
        SyntaxError::new(kind, token.span.start, detail)
    })?;
    if positive && value == 0 {
        return Err(SyntaxError::new(
            kind,
            token.span.start,
            "integer is outside the permitted range",
        ));
    }
    Ok(value)
}
