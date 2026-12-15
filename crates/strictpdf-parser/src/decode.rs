//! Decoding of the streams the parser itself needs: cross-reference streams
//! and object streams (ISO 32000-1 §7.4, §7.5.7, §7.5.8).
//!
//! Only unfiltered data and a single `FlateDecode` filter (with optional
//! predictor) are accepted. Anything else is reported as unsupported rather
//! than guessed at. The decoders themselves live in `strictpdf-filters`; this
//! module only maps stream dictionaries to their parameters.

use std::borrow::Cow;
use std::collections::BTreeSet;

use strictpdf_core::{BudgetKind, WorkBudget};
use strictpdf_filters::lzw::LzwParams;
use strictpdf_filters::{DecodeError, Predictor, flate};

use crate::error::{SyntaxError, SyntaxErrorKind as Kind};
use crate::structure::unsigned;
use crate::{Dictionary, IndirectObject, Lookup, Value, ValueKind};

fn fail(kind: Kind, offset: usize, detail: &'static str) -> SyntaxError {
    SyntaxError::new(kind, offset, detail)
}

/// A non-negative integer value. Overflow is a resource limit, anything
/// else that is not a non-negative integer is `kind`.
pub(crate) fn non_negative(value: &Value, kind: Kind) -> Result<u64, SyntaxError> {
    let ValueKind::Integer(number) = &value.kind else {
        return Err(fail(
            kind,
            value.span.start,
            "expected non-negative integer",
        ));
    };
    unsigned(number.spelling()).map_err(|overflow| {
        if overflow {
            fail(
                Kind::ResourceLimit,
                value.span.start,
                "integer exceeds supported range",
            )
        } else {
            fail(kind, value.span.start, "expected non-negative integer")
        }
    })
}

/// Fails on the first key that appears twice.
pub(crate) fn require_unique_keys(
    dictionary: &Dictionary,
    detail: &'static str,
) -> Result<(), SyntaxError> {
    let mut seen = BTreeSet::new();
    for entry in dictionary.iter() {
        if !seen.insert(entry.key.as_slice()) {
            return Err(fail(
                Kind::DuplicateTrailerKey,
                entry.key_span.start,
                detail,
            ));
        }
    }
    Ok(())
}

/// The value of a key known to be unique (see [`require_unique_keys`]).
pub(crate) fn field<'d>(dictionary: &'d Dictionary, key: &[u8]) -> Option<&'d Value> {
    match dictionary.get(key) {
        Lookup::Unique(entry) | Lookup::Duplicate(entry, _) => Some(&entry.value),
        Lookup::Missing => None,
    }
}

/// The Flate predictor described by a `/DecodeParms` value: absent, `null`
/// or a dictionary of direct values (ISO 32000-1 §7.4.4.4, Table 8).
/// Unknown keys are unsupported; duplicate keys and invalid values are
/// errors at the offending value.
pub fn flate_predictor(params: Option<&Value>) -> Result<Predictor, SyntaxError> {
    let offset = params.map_or(0, |value| value.span.start);
    parameters(params, offset, false).map(|lzw| lzw.predictor)
}

/// The LZW parameters described by a `/DecodeParms` value, as
/// [`flate_predictor`] reads it, plus `/EarlyChange` (0 or 1, default 1;
/// ISO 32000-1 §7.4.4.4, Table 8).
pub fn lzw_parameters(params: Option<&Value>) -> Result<LzwParams, SyntaxError> {
    parameters(params, params.map_or(0, |value| value.span.start), true)
}

fn parameters(value: Option<&Value>, offset: usize, lzw: bool) -> Result<LzwParams, SyntaxError> {
    let mut early_change = true;
    let mut result = Predictor::NONE;
    let Some(value) = value else {
        return Ok(LzwParams::default());
    };
    if matches!(value.kind, ValueKind::Null) {
        return Ok(LzwParams::default());
    }
    let Some(dictionary) = value.as_dictionary() else {
        return Err(fail(
            Kind::InvalidDecodeParms,
            value.span.start,
            "decode parameters must be a dictionary or null",
        ));
    };
    let mut seen = BTreeSet::new();
    for entry in dictionary.iter() {
        if !seen.insert(entry.key.as_slice()) {
            return Err(fail(
                Kind::DuplicateTrailerKey,
                entry.key_span.start,
                "duplicate predictor parameter",
            ));
        }
        let number = |value: &Value| non_negative(value, Kind::InvalidDecodeParms);
        let size = |value: &Value| {
            usize::try_from(number(value)?).map_err(|_| {
                fail(
                    Kind::ResourceLimit,
                    value.span.start,
                    "predictor parameter exceeds platform",
                )
            })
        };
        match entry.key.as_slice() {
            b"Predictor" => result.mode = number(&entry.value)?,
            b"Colors" => result.colors = size(&entry.value)?,
            b"BitsPerComponent" => result.bits = size(&entry.value)?,
            b"Columns" => result.columns = size(&entry.value)?,
            b"EarlyChange" if lzw => {
                early_change = match number(&entry.value)? {
                    0 => false,
                    1 => true,
                    _ => {
                        return Err(fail(
                            Kind::InvalidDecodeParms,
                            entry.value.span.start,
                            "EarlyChange must be 0 or 1",
                        ));
                    }
                }
            }
            _ => {
                return Err(fail(
                    Kind::UnsupportedSyntax,
                    entry.key_span.start,
                    "unsupported decode parameter",
                ));
            }
        }
    }
    if !matches!(result.mode, 1 | 2 | 10..=15)
        || result.colors == 0
        || result.columns == 0
        || !matches!(result.bits, 1 | 2 | 4 | 8 | 16)
    {
        return Err(fail(
            Kind::InvalidDecodeParms,
            offset,
            "invalid predictor parameters",
        ));
    }
    if result.mode == 1
        && [b"Colors".as_slice(), b"BitsPerComponent", b"Columns"]
            .iter()
            .any(|key| seen.contains(key))
    {
        return Err(fail(
            Kind::InvalidDecodeParms,
            offset,
            "predictor dimensions require Predictor greater than 1",
        ));
    }
    if result.mode == 2 && result.bits != 8 {
        return Err(fail(
            Kind::UnsupportedSyntax,
            offset,
            "TIFF predictor bit depth is unsupported",
        ));
    }
    Ok(LzwParams {
        early_change,
        predictor: result,
    })
}

fn map_decode_error(error: DecodeError, offset: usize) -> SyntaxError {
    match error {
        DecodeError::InvalidFlate(detail) => fail(Kind::InvalidFlate, offset, detail),
        DecodeError::InvalidPredictor(detail) => fail(Kind::InvalidPredictor, offset, detail),
        DecodeError::ResourceLimit(detail) => fail(Kind::ResourceLimit, offset, detail),
        _ => fail(
            Kind::UnsupportedSyntax,
            offset,
            "unsupported decode failure",
        ),
    }
}

/// Decodes the data of `object`'s stream. The dictionary's keys must already
/// be known to be unique. Output never exceeds `limit` bytes.
///
/// Charges `budget` the work done: the bytes of unfiltered data, or what
/// the Flate decode touched, capped by the remaining budget.
pub(crate) fn decode_stream<'a>(
    input: &'a [u8],
    object: &IndirectObject,
    dictionary: &Dictionary,
    limit: usize,
    budget: &mut WorkBudget,
) -> Result<Cow<'a, [u8]>, SyntaxError> {
    let Some(stream) = &object.stream else {
        return Err(fail(
            Kind::InvalidStream,
            object.span.start,
            "object is not a stream",
        ));
    };
    let offset = stream.data.start;
    let encoded = stream
        .data
        .slice(input)
        .ok_or_else(|| fail(Kind::InvalidOffset, offset, "stream data outside input"))?;
    let params = field(dictionary, b"DecodeParms");
    let Some(filter) = field(dictionary, b"Filter") else {
        if let Some(value) = params {
            return Err(fail(
                Kind::UnsupportedSyntax,
                value.span.start,
                "decode parameters without a filter are unsupported",
            ));
        }
        if encoded.len() > limit {
            return Err(fail(
                Kind::ResourceLimit,
                offset,
                "decoded stream size limit exceeded",
            ));
        }
        SyntaxError::charge(budget, encoded.len(), offset)?;
        return Ok(Cow::Borrowed(encoded));
    };
    let (name, in_array) = match &filter.kind {
        ValueKind::Name(name) => (name.as_slice(), false),
        ValueKind::Array(items) => match items.as_slice() {
            [only] => match &only.kind {
                ValueKind::Name(name) => (name.as_slice(), true),
                _ => {
                    return Err(fail(
                        Kind::InvalidFilter,
                        only.span.start,
                        "filter array element must be a name",
                    ));
                }
            },
            _ => {
                return Err(fail(
                    Kind::UnsupportedSyntax,
                    filter.span.start,
                    "multiple or empty filter pipelines are unsupported",
                ));
            }
        },
        _ => {
            return Err(fail(
                Kind::InvalidFilter,
                filter.span.start,
                "filter must be a name or array",
            ));
        }
    };
    if name != b"FlateDecode" {
        return Err(fail(
            Kind::UnsupportedSyntax,
            filter.span.start,
            "unsupported stream filter",
        ));
    }
    let params = match params {
        Some(value) if in_array => match &value.kind {
            ValueKind::Null => None,
            ValueKind::Dictionary(_) => Some(value),
            ValueKind::Array(items) => match items.as_slice() {
                [only] => Some(only),
                _ => {
                    return Err(fail(
                        Kind::InvalidDecodeParms,
                        value.span.start,
                        "filter and parameter array lengths differ",
                    ));
                }
            },
            _ => {
                return Err(fail(
                    Kind::InvalidDecodeParms,
                    value.span.start,
                    "filter array requires a parameter dictionary or array",
                ));
            }
        },
        other => other,
    };
    let predictor = parameters(params, offset, false)?.predictor;
    let work_left = usize::try_from(budget.remaining(BudgetKind::Work)).unwrap_or(usize::MAX);
    let Some(work_limit) = flate::output_limit_for_work(encoded.len(), predictor, work_left) else {
        return Err(SyntaxError::exhausted(budget, offset));
    };
    let capped = work_limit < limit;
    let (result, work) = flate::decode_counted(encoded, predictor, limit.min(work_limit));
    SyntaxError::charge(budget, work, offset)?;
    match result {
        Ok(bytes) => Ok(Cow::Owned(bytes)),
        Err(DecodeError::ResourceLimit(_)) if capped => Err(SyntaxError::exhausted(budget, offset)),
        Err(error) => Err(map_decode_error(error, offset)),
    }
}
