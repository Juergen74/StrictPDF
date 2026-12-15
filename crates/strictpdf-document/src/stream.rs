//! Stream access: declared filters and decoding (ISO 32000-1 §7.3.8, §7.4).
//!
//! The raw bytes of a stream are always available once its object
//! resolves. Decoding is offered only for filter chains StrictPDF supports
//! (any chain of `ASCIIHexDecode`, `ASCII85Decode`, `LZWDecode`,
//! `FlateDecode` and `RunLengthDecode`, LZW and Flate with or without
//! predictor; image filters such as `DCTDecode` are not decoded) and is never partial:
//! either every stage decodes or no bytes are returned. Decoded bytes are
//! in their own coordinate space; [`DecodedStream::provenance_of`] labels
//! them as such and never invents a file offset.

use std::borrow::Cow;
use std::sync::Arc;

use strictpdf_core::{
    BudgetKind, ByteSpan, DecodedSpan, IncompleteReason, ObjRef, Provenance, RetainedCharge,
    WorkBudget,
};
use strictpdf_filters::lzw::{self, LzwParams};
use strictpdf_filters::{DecodeError, Predictor, ascii_hex, ascii85, flate, run_length};
use strictpdf_parser::{EntryKind, Value, ValueKind, flate_predictor, lzw_parameters};

use crate::{Deref, Document, Field, ResolvedObject};

/// One stage of a stream's filter chain, as declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredFilter {
    /// The filter name, without `/`.
    pub name: Vec<u8>,
    /// The stage's decode parameters (a dictionary), read through
    /// references; `None` when absent or `null`.
    pub params: Option<Value>,
    /// Span of the name in the stream object's coordinates.
    pub span: ByteSpan,
}

/// The `/Filter` and `/DecodeParms` declaration of a stream.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FilterChain {
    /// The stages in decoding order; empty for unfiltered data.
    Declared(Vec<DeclaredFilter>),
    /// The declaration contradicts ISO 32000-1 Table 5: a duplicate key, a
    /// filter that is not a name, or parameters that do not match the
    /// filters. `at` is in the stream object's coordinates.
    Malformed { detail: &'static str, at: ByteSpan },
    /// The declaration could not be read (budget, unresolvable reference).
    Incomplete(IncompleteReason),
}

/// A stream object and its declared filters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamAccess {
    pub object: Arc<ResolvedObject>,
    /// The encoded data in the file.
    pub data: ByteSpan,
    pub filters: FilterChain,
}

/// Decoded stream data and where it came from.
#[derive(Debug)]
pub struct DecodedStream<'a> {
    pub stream: ObjRef,
    /// Borrowed from the input when the stream is unfiltered.
    pub bytes: Cow<'a, [u8]>,
    /// The encoded data in the file.
    pub data: ByteSpan,
    _charge: Option<RetainedCharge>,
}

impl DecodedStream<'_> {
    /// True when at least one filter was applied.
    pub fn is_filtered(&self) -> bool {
        matches!(self.bytes, Cow::Owned(_))
    }

    /// Provenance of `span` in the decoded bytes. The file span is the
    /// whole encoded data, never a guessed offset inside it.
    pub fn provenance_of(&self, span: ByteSpan) -> Provenance {
        Provenance::at(self.data)
            .with_object(self.stream)
            .with_decoded(DecodedSpan {
                stream: self.stream,
                span,
            })
    }
}

/// The outcome of decoding a stream.
#[derive(Debug)]
#[non_exhaustive]
pub enum Decoded<'a> {
    Data(DecodedStream<'a>),
    /// A filter (by name) or another feature StrictPDF does not decode.
    Unsupported {
        feature: Cow<'static, str>,
    },
    /// The data or a declaration is invalid. Nothing is returned.
    Invalid {
        detail: &'static str,
        at: Provenance,
    },
    Incomplete(IncompleteReason),
}

fn exhausted(kind: BudgetKind) -> IncompleteReason {
    IncompleteReason::BudgetExhausted { resource: kind }
}

fn len_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

impl<'a> Document<'a> {
    /// The stream access for `object`, or `None` if it is not a stream.
    pub fn stream(
        &self,
        object: &Arc<ResolvedObject>,
        budget: &mut WorkBudget,
    ) -> Option<StreamAccess> {
        let stream = object.stream.as_ref()?;
        let dictionary = object.body.as_dictionary()?;
        let filters = self.filter_chain(dictionary, budget);
        Some(StreamAccess {
            object: Arc::clone(object),
            data: stream.data,
            filters,
        })
    }

    /// The encoded bytes of a stream.
    pub fn raw(&self, access: &StreamAccess) -> &'a [u8] {
        access.data.slice(self.input).unwrap_or_default()
    }

    fn filter_chain(
        &self,
        dictionary: &strictpdf_parser::Dictionary,
        budget: &mut WorkBudget,
    ) -> FilterChain {
        let read = |field: Field<'_>| -> Result<Option<Value>, FilterChain> {
            match field {
                Field::Absent => Ok(None),
                Field::Duplicate(_, second) => Err(FilterChain::Malformed {
                    detail: "duplicate filter declaration key",
                    at: second.key_span,
                }),
                Field::Present(_, Deref::Null(_)) => Ok(None),
                Field::Present(_, Deref::Value(value)) => Ok(Some(value.value().clone())),
                Field::Present(_, Deref::Incomplete(reason)) | Field::Incomplete(reason) => {
                    Err(FilterChain::Incomplete(reason))
                }
            }
        };
        let filter = match read(self.field(dictionary, b"Filter", budget)) {
            Ok(filter) => filter,
            Err(chain) => return chain,
        };
        let params = match read(self.field(dictionary, b"DecodeParms", budget)) {
            Ok(params) => params,
            Err(chain) => return chain,
        };
        let malformed = |detail, at| FilterChain::Malformed { detail, at };
        // Normalise to (name value, params value) pairs.
        let mut stages: Vec<(Value, Option<Value>)> = Vec::new();
        match (filter, params) {
            (None, None) => {}
            (None, Some(params)) => {
                return malformed("decode parameters without a filter", params.span);
            }
            (Some(filter), params) => match filter.kind {
                ValueKind::Array(names) => {
                    let params = match params {
                        None => vec![None; names.len()],
                        Some(Value {
                            kind: ValueKind::Array(items),
                            span,
                        }) => {
                            if items.len() != names.len() {
                                return malformed(
                                    "filter and parameter arrays differ in length",
                                    span,
                                );
                            }
                            items.into_iter().map(Some).collect()
                        }
                        Some(other) => {
                            return malformed("a filter array needs a parameter array", other.span);
                        }
                    };
                    stages.extend(names.into_iter().zip(params));
                }
                ValueKind::Name(_) => {
                    if let Some(params) = &params
                        && matches!(params.kind, ValueKind::Array(_))
                    {
                        return malformed(
                            "a single filter needs a parameter dictionary",
                            params.span,
                        );
                    }
                    stages.push((filter, params));
                }
                _ => return malformed("filter must be a name or an array", filter.span),
            },
        }
        let mut declared = Vec::with_capacity(stages.len());
        for (name, params) in stages {
            let name = match self.deref(&name, budget) {
                Deref::Value(value) => match &value.value().kind {
                    ValueKind::Name(bytes) => DeclaredFilter {
                        name: bytes.clone(),
                        params: None,
                        span: name.span,
                    },
                    _ => return malformed("filter must be a name", name.span),
                },
                Deref::Null(_) => return malformed("filter must be a name", name.span),
                Deref::Incomplete(reason) => return FilterChain::Incomplete(reason),
            };
            let params = match params.as_ref().map(|p| self.deref(p, budget)) {
                None | Some(Deref::Null(_)) => None,
                Some(Deref::Value(value)) => match value.value().kind {
                    ValueKind::Dictionary(_) => Some(value.value().clone()),
                    _ => {
                        return malformed(
                            "decode parameters must be a dictionary",
                            params.map_or(name.span, |p| p.span),
                        );
                    }
                },
                Some(Deref::Incomplete(reason)) => return FilterChain::Incomplete(reason),
            };
            declared.push(DeclaredFilter { params, ..name });
        }
        FilterChain::Declared(declared)
    }

    /// Decodes a stream through its whole filter chain.
    ///
    /// Charges the work the decode actually did (encoded, inflated and output
    /// bytes, never a worst-case reservation) and decoded bytes for the
    /// output, and holds the output against the retained budget while it lives.
    pub fn decode(&self, access: &StreamAccess, budget: &mut WorkBudget) -> Decoded<'a> {
        let origin = access.object.origin;
        let in_object = |span: ByteSpan| origin.provenance_of(span);
        let stages = match &access.filters {
            FilterChain::Declared(stages) => stages,
            FilterChain::Malformed { detail, at } => {
                return Decoded::Invalid {
                    detail,
                    at: in_object(*at),
                };
            }
            FilterChain::Incomplete(reason) => return Decoded::Incomplete(reason.clone()),
        };
        if self.is_encrypted() {
            return Decoded::Unsupported {
                feature: Cow::Borrowed("stream data of an encrypted document"),
            };
        }
        if access
            .object
            .stream
            .as_ref()
            .is_some_and(|s| s.external.is_some())
        {
            return Decoded::Unsupported {
                feature: Cow::Borrowed("stream data in an external file"),
            };
        }
        let raw = self.raw(access);
        let data = DecodedStream {
            stream: origin.id,
            bytes: Cow::Borrowed(raw),
            data: access.data,
            _charge: None,
        };
        if stages.is_empty() {
            return Decoded::Data(data);
        }
        // Each stage is capped by both budgets, so the work it does can never
        // exceed what is left, and charged the work it actually did. Only
        // the final output counts as decoded bytes and is retained.
        // Every stage must be decodable before any work is done.
        let mut filters = Vec::with_capacity(stages.len());
        for stage in stages {
            match Filter::of(stage) {
                Ok(filter) => filters.push(filter),
                Err(Unusable::Unsupported(feature)) => return Decoded::Unsupported { feature },
                Err(Unusable::Invalid(detail)) => {
                    let span = stage.params.as_ref().map_or(stage.span, |p| p.span);
                    return Decoded::Invalid {
                        detail,
                        at: in_object(span),
                    };
                }
            }
        }
        let mut bytes: Cow<'a, [u8]> = Cow::Borrowed(raw);
        for filter in filters {
            let work_left =
                usize::try_from(budget.remaining(BudgetKind::Work)).unwrap_or(usize::MAX);
            let Some(work_limit) = strictpdf_filters::output_limit_for_work(
                bytes.len(),
                filter.predictor(),
                work_left,
            ) else {
                return Decoded::Incomplete(exhausted(BudgetKind::Work));
            };
            let decoded_left =
                usize::try_from(budget.remaining(BudgetKind::DecodedBytes)).unwrap_or(usize::MAX);
            let limit = self.limits.stream_bytes.min(decoded_left).min(work_limit);
            let limited_by = if limit == self.limits.stream_bytes {
                None
            } else if work_limit < decoded_left.min(self.limits.stream_bytes) {
                Some(BudgetKind::Work)
            } else {
                Some(BudgetKind::DecodedBytes)
            };
            let (result, work) = filter.decode(&bytes, limit);
            if budget.charge(BudgetKind::Work, len_u64(work)).is_err() {
                return Decoded::Incomplete(exhausted(BudgetKind::Work));
            }
            match result {
                Ok(output) => bytes = Cow::Owned(output),
                Err(error) => return decode_error(error, limited_by, &data),
            }
        }
        if budget
            .charge(BudgetKind::DecodedBytes, len_u64(bytes.len()))
            .is_err()
        {
            return Decoded::Incomplete(exhausted(BudgetKind::DecodedBytes));
        }
        let Ok(charge) = budget.retain(bytes.len()) else {
            return Decoded::Incomplete(exhausted(BudgetKind::RetainedBytes));
        };
        Decoded::Data(DecodedStream {
            bytes,
            _charge: Some(charge),
            ..data
        })
    }

    /// Every stream object in effect in the selected revision, reachable
    /// from the Catalog or not, in object-number order. Object streams and
    /// xref streams are included; streams are never compressed.
    pub fn stream_objects(&self, budget: &mut WorkBudget) -> Result<Vec<ObjRef>, IncompleteReason> {
        let mut streams = Vec::new();
        for effective in self.entries(budget)?.values() {
            let EntryKind::InUse { offset } = effective.entry.kind else {
                continue;
            };
            if self
                .inventory
                .object_at(offset)
                .is_some_and(|object| object.stream_data.is_some())
            {
                streams.push(effective.id());
            }
        }
        Ok(streams)
    }
}

/// A filter stage StrictPDF decodes, with its parameters.
#[derive(Debug, Clone, Copy)]
enum Filter {
    AsciiHex,
    Ascii85,
    Lzw(LzwParams),
    Flate(Predictor),
    RunLength,
}

/// Why a declared stage cannot be decoded.
enum Unusable {
    Unsupported(Cow<'static, str>),
    Invalid(&'static str),
}

impl Filter {
    /// The decoder for `stage`. Names are the full names of ISO 32000-1
    /// Table 6; the abbreviations are for inline images only (§8.9.7).
    fn of(stage: &DeclaredFilter) -> Result<Self, Unusable> {
        let filter = match stage.name.as_slice() {
            b"ASCIIHexDecode" => Self::AsciiHex,
            b"ASCII85Decode" => Self::Ascii85,
            b"RunLengthDecode" => Self::RunLength,
            b"FlateDecode" | b"LZWDecode" => {
                let mut nested = false;
                if let Some(params) = &stage.params {
                    params.walk(&mut |v| nested |= matches!(v.kind, ValueKind::Reference(_)));
                }
                if nested {
                    return Err(Unusable::Unsupported(Cow::Borrowed(
                        "indirect decode parameter values",
                    )));
                }
                let params = without_inert_dimensions(stage.params.as_ref());
                let read = if stage.name == b"FlateDecode" {
                    flate_predictor(params.as_ref()).map(Self::Flate)
                } else {
                    lzw_parameters(params.as_ref()).map(Self::Lzw)
                };
                return read.map_err(|error| {
                    if error.is_inconclusive() {
                        Unusable::Unsupported(Cow::Borrowed(error.detail))
                    } else {
                        Unusable::Invalid(error.detail)
                    }
                });
            }
            name => {
                return Err(Unusable::Unsupported(Cow::Owned(format!(
                    "{} filter",
                    String::from_utf8_lossy(name)
                ))));
            }
        };
        Ok(filter)
    }

    /// The predictor that shapes the stage's work bound.
    fn predictor(self) -> Predictor {
        match self {
            Self::Flate(predictor) => predictor,
            Self::Lzw(params) => params.predictor,
            _ => Predictor::NONE,
        }
    }

    /// Decodes one stage; also returns the work it did.
    fn decode(self, encoded: &[u8], limit: usize) -> (Result<Vec<u8>, DecodeError>, usize) {
        match self {
            Self::AsciiHex => ascii_hex::decode_counted(encoded, limit),
            Self::Ascii85 => ascii85::decode_counted(encoded, limit),
            Self::Lzw(params) => lzw::decode_counted(encoded, params, limit),
            Self::Flate(predictor) => flate::decode_counted(encoded, predictor, limit),
            Self::RunLength => run_length::decode_counted(encoded, limit),
        }
    }
}

fn decode_error(
    error: DecodeError,
    limited_by: Option<BudgetKind>,
    data: &DecodedStream<'_>,
) -> Decoded<'static> {
    if let (DecodeError::ResourceLimit(_), Some(kind)) = (error, limited_by) {
        return Decoded::Incomplete(exhausted(kind));
    }
    match error {
        DecodeError::ResourceLimit(detail) => Decoded::Unsupported {
            feature: Cow::Borrowed(detail),
        },
        DecodeError::InvalidFlate(detail)
        | DecodeError::InvalidPredictor(detail)
        | DecodeError::InvalidData(detail) => Decoded::Invalid {
            detail,
            at: Provenance::at(data.data).with_object(data.stream),
        },
        _ => Decoded::Unsupported {
            feature: Cow::Borrowed("unknown decode failure"),
        },
    }
}

/// Table 8 says `/Colors`, `/BitsPerComponent` and `/Columns` may be used
/// only with a `/Predictor` greater than 1. Without one they cannot change
/// the decoded bytes, so they do not block decoding here; the declaration
/// itself stays visible in [`FilterChain::Declared`] for checks that care.
fn without_inert_dimensions(params: Option<&Value>) -> Option<Value> {
    let params = params?;
    let Some(dictionary) = params.as_dictionary() else {
        return Some(params.clone());
    };
    let predictor = dictionary
        .get(b"Predictor")
        .unique()
        .and_then(Value::as_integer);
    let has_predictor_key = dictionary.iter().any(|e| e.key == b"Predictor");
    if predictor.is_some_and(|p| p > 1) || (has_predictor_key && predictor.is_none()) {
        return Some(params.clone());
    }
    let mut kept = dictionary.clone();
    kept.entries.retain(|e| {
        !matches!(
            e.key.as_slice(),
            b"Colors" | b"BitsPerComponent" | b"Columns"
        )
    });
    Some(Value {
        span: params.span,
        kind: ValueKind::Dictionary(kept),
    })
}
