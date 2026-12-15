//! Object streams (ISO 32000-1 §7.5.7).

use std::collections::BTreeSet;

use strictpdf_core::{ByteSpan, ObjRef, WorkBudget};

use crate::decode::{decode_stream, field, non_negative, require_unique_keys};
use crate::error::{SyntaxError, SyntaxErrorKind as Kind};
use crate::lexer::{TokenKind, is_regular};
use crate::{IndirectObject, ObjectLimits, Parser, StructureLimits, Value, ValueKind};

/// A decoded object stream whose header and every member have been checked.
///
/// Members are validated when the stream is parsed but their values are not
/// kept, so that a large stream does not hold every object in memory at
/// once; [`ObjectStream::value`] parses one member on demand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectStream {
    pub container: ObjRef,
    /// `/First`: where the first member starts in the decoded data.
    pub first: usize,
    /// The decoded stream data. All member spans are offsets into it.
    pub data: Vec<u8>,
    /// True when the data was decoded through a filter.
    pub filtered: bool,
    /// `/Extends`: the object stream this one belongs with. It only groups
    /// streams and does not change how members are read.
    pub extends: Option<ObjRef>,
    /// Members in header order; a type-2 xref entry's index selects one.
    pub members: Vec<CompressedObject>,
}

/// One object stored in an object stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressedObject {
    /// Object number. Compressed objects always have generation 0.
    pub number: u32,
    /// From the member's start to the next member's start (or the end of
    /// the data), in decoded coordinates.
    pub span: ByteSpan,
    /// The member's value, in decoded coordinates.
    pub value_span: ByteSpan,
}

impl CompressedObject {
    pub fn id(&self) -> ObjRef {
        ObjRef::new(self.number, 0)
    }
}

impl ObjectStream {
    /// The member at `index`, as addressed by a type-2 xref entry.
    pub fn member(&self, index: u64) -> Option<&CompressedObject> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.members.get(index))
    }

    /// Parses the value of the member at `index`. Spans in the value are
    /// decoded coordinates.
    pub fn value(&self, index: usize, limits: ObjectLimits) -> Result<Value, SyntaxError> {
        let member = self.members.get(index).ok_or_else(|| {
            SyntaxError::new(
                Kind::InvalidCompressedObject,
                0,
                "object stream member index out of range",
            )
        })?;
        parse_member(&self.data, member.span, limits)
    }
}

fn fail(kind: Kind, offset: usize, detail: &'static str) -> SyntaxError {
    SyntaxError::new(kind, offset, detail)
}

/// Parses the single value of a member. Errors are in decoded coordinates.
fn parse_member(data: &[u8], span: ByteSpan, limits: ObjectLimits) -> Result<Value, SyntaxError> {
    let exactly_one = |offset| {
        fail(
            Kind::InvalidCompressedObject,
            offset,
            "compressed body must contain exactly one non-reference value",
        )
    };
    let structural = |error: SyntaxError| {
        if error.kind == Kind::UnsupportedSyntax
            && error.detail == "structural keyword belongs to a later parser stage"
        {
            fail(
                Kind::InvalidCompressedObject,
                error.offset,
                "structural keyword in compressed object",
            )
        } else {
            error
        }
    };
    let slice = data.get(..span.end).unwrap_or_default();
    let mut parser = Parser::new(slice, limits)?;
    parser.seek(span.start)?;
    let value = parser
        .next_value()
        .map_err(structural)?
        .ok_or_else(|| exactly_one(span.start))?;
    if value.span.start != span.start {
        return Err(fail(
            Kind::InvalidCompressedObject,
            span.start,
            "compressed object offset must identify its value",
        ));
    }
    if matches!(value.kind, ValueKind::Reference(_)) {
        return Err(exactly_one(value.span.start));
    }
    if let Some(extra) = parser.next_value().map_err(structural)? {
        return Err(exactly_one(extra.span.start));
    }
    Ok(value)
}

/// The last line of `bytes` contains a comment start.
fn last_line_has_comment(bytes: &[u8]) -> bool {
    let line = bytes
        .iter()
        .rposition(|b| matches!(b, b'\r' | b'\n'))
        .map_or(bytes, |i| bytes.get(i + 1..).unwrap_or_default());
    line.contains(&b'%')
}

fn splits_token(data: &[u8], at: usize) -> bool {
    at > 0
        && data.get(at - 1).copied().is_some_and(is_regular)
        && data.get(at).copied().is_some_and(is_regular)
}

/// Parses and decodes the object stream `object` and checks its header and
/// every member.
///
/// Rejected rather than guessed: an indirect `/Length` (the
/// caller resolves it before calling), filters other than a single
/// `FlateDecode`, members that are references or more than one value,
/// structural keywords, and comments or tokens that cross a member boundary.
pub fn parse_object_stream(
    input: &[u8],
    object: &IndirectObject,
    limits: StructureLimits,
    budget: &mut WorkBudget,
) -> Result<ObjectStream, SyntaxError> {
    let offset = object.span.start;
    let container = object.id;
    let Some(dict) = object.body.as_dictionary() else {
        return Err(fail(
            Kind::InvalidObjectStream,
            offset,
            "object stream must have a dictionary",
        ));
    };
    if object.stream.is_none() {
        return Err(fail(
            Kind::InvalidObjectStream,
            offset,
            "object stream must be a stream",
        ));
    }
    require_unique_keys(dict, "duplicate object stream dictionary key")?;
    if field(dict, b"Type").and_then(Value::as_name) != Some(b"ObjStm") {
        return Err(fail(
            Kind::InvalidObjectStream,
            offset,
            "container is not /Type /ObjStm",
        ));
    }
    let get = |key: &[u8], detail| -> Result<usize, SyntaxError> {
        let value =
            field(dict, key).ok_or_else(|| fail(Kind::InvalidObjectStream, offset, detail))?;
        let number = non_negative(value, Kind::InvalidObjectStream)?;
        usize::try_from(number).map_err(|_| {
            fail(
                Kind::ResourceLimit,
                value.span.start,
                "object stream value exceeds platform",
            )
        })
    };
    let count = get(b"N", "missing object stream N")?;
    if count > limits.xref_entries {
        return Err(fail(
            Kind::ResourceLimit,
            offset,
            "object stream member limit exceeded",
        ));
    }
    let first = get(b"First", "missing object stream First")?;
    let extends = field(dict, b"Extends")
        .map(|value| {
            value.as_reference().ok_or_else(|| {
                fail(
                    Kind::InvalidObjectStream,
                    value.span.start,
                    "object stream Extends must be an indirect reference",
                )
            })
        })
        .transpose()?;
    let decoded = decode_stream(input, object, dict, limits.stream_bytes, budget)?;
    let filtered = matches!(decoded, std::borrow::Cow::Owned(_));
    let data = decoded.into_owned();
    let in_data = |error: SyntaxError| error.in_decoded(container, offset);
    if first > data.len() {
        return Err(fail(
            Kind::InvalidObjectStream,
            offset,
            "First exceeds decoded stream",
        ));
    }

    // Header: N pairs of object number and relative offset.
    let header = data.get(..first).unwrap_or_default();
    let mut parser = Parser::new(header, limits.object).map_err(in_data)?;
    let next_integer = |parser: &mut Parser<'_>| -> Result<u64, SyntaxError> {
        let token = parser.next_token()?.ok_or_else(|| {
            fail(
                Kind::InvalidObjectStream,
                header.len(),
                "too few object stream header pairs",
            )
        })?;
        let TokenKind::Integer(spelling) = &token.kind else {
            return Err(fail(
                Kind::InvalidObjectStream,
                token.span.start,
                "object stream header requires integer pairs",
            ));
        };
        crate::structure::unsigned(spelling).map_err(|overflow| {
            if overflow {
                fail(
                    Kind::ResourceLimit,
                    token.span.start,
                    "object stream header integer exceeds supported range",
                )
            } else {
                fail(
                    Kind::InvalidObjectStream,
                    token.span.start,
                    "object stream header requires non-negative integers",
                )
            }
        })
    };
    let mut pairs: Vec<(u32, usize)> = Vec::new();
    pairs
        .try_reserve_exact(count)
        .map_err(|_| SyntaxError::allocation(offset, "object stream member allocation failed"))?;
    let mut numbers = BTreeSet::new();
    for _ in 0..count {
        let number = next_integer(&mut parser).map_err(in_data)?;
        let relative = next_integer(&mut parser).map_err(in_data)?;
        if number == 0 || numbers.contains(&number) {
            return Err(in_data(fail(
                Kind::InvalidObjectStream,
                parser.position(),
                "invalid or duplicate compressed object number",
            )));
        }
        let number = u32::try_from(number)
            .ok()
            .filter(|number| *number <= limits.object_number)
            .ok_or_else(|| {
                in_data(fail(
                    Kind::ResourceLimit,
                    parser.position(),
                    "compressed object number exceeds limit",
                ))
            })?;
        numbers.insert(u64::from(number));
        let relative = usize::try_from(relative).map_err(|_| {
            in_data(fail(
                Kind::ResourceLimit,
                parser.position(),
                "object stream offset exceeds platform",
            ))
        })?;
        let increasing = match pairs.last() {
            None => relative == 0,
            Some(&(_, prior)) => relative > prior,
        };
        if !increasing {
            return Err(in_data(fail(
                Kind::InvalidObjectStream,
                parser.position(),
                "object stream offsets must begin at zero and increase",
            )));
        }
        pairs.push((number, relative));
    }
    if let Some(token) = parser.next_token().map_err(in_data)? {
        return Err(in_data(fail(
            Kind::InvalidObjectStream,
            token.span.start,
            "extra object stream header tokens",
        )));
    }
    if first < data.len() && last_line_has_comment(header) {
        return Err(in_data(fail(
            Kind::InvalidObjectStream,
            first,
            "object stream header comment crosses First",
        )));
    }
    if splits_token(&data, first) {
        return Err(in_data(fail(
            Kind::InvalidObjectStream,
            first,
            "object stream header ends inside a token",
        )));
    }
    if count == 0 && first != data.len() {
        return Err(fail(
            Kind::UnsupportedSyntax,
            offset,
            "empty object stream with body data is unsupported",
        ));
    }

    // Members: each value lies between its offset and the next member's.
    let outside = |at| {
        in_data(fail(
            Kind::InvalidObjectStream,
            at,
            "object stream offset outside decoded body",
        ))
    };
    let mut members = Vec::new();
    members
        .try_reserve_exact(count)
        .map_err(|_| SyntaxError::allocation(offset, "object stream member allocation failed"))?;
    let mut spans = Vec::new();
    spans
        .try_reserve_exact(count)
        .map_err(|_| SyntaxError::allocation(offset, "object stream member allocation failed"))?;
    for (i, &(_, relative)) in pairs.iter().enumerate() {
        let start = first
            .checked_add(relative)
            .filter(|start| *start < data.len())
            .ok_or_else(|| outside(first))?;
        let end = match pairs.get(i + 1) {
            Some(&(_, next)) => first
                .checked_add(next)
                .filter(|end| *end <= data.len())
                .ok_or_else(|| outside(first))?,
            None => data.len(),
        };
        if splits_token(&data, start) {
            return Err(in_data(fail(
                Kind::InvalidCompressedObject,
                start,
                "compressed object begins inside a token",
            )));
        }
        spans.push(ByteSpan::new(start, end).ok_or_else(|| outside(start))?);
    }
    for (&(number, _), &span) in pairs.iter().zip(&spans) {
        let end = span.end;
        let value = parse_member(&data, span, limits.object).map_err(in_data)?;
        if end < data.len()
            && last_line_has_comment(data.get(value.span.end..end).unwrap_or_default())
        {
            return Err(in_data(fail(
                Kind::InvalidCompressedObject,
                value.span.end,
                "compressed object comment crosses next boundary",
            )));
        }
        members.push(CompressedObject {
            number,
            span,
            value_span: value.span,
        });
    }
    Ok(ObjectStream {
        container,
        first,
        data,
        filtered,
        extends,
        members,
    })
}
