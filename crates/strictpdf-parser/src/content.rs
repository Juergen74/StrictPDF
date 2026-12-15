//! Content-stream tokenizer (ISO 32000-1 §7.8.2, §8.9.7): operands and
//! operators with spans, and inline images. No interpretation.
//!
//! Inline image data has no declared length in PDF 1.7. The tokenizer
//! never searches for `EI`: it stops after `ID` and hands the image header
//! to the caller, who works out where the data ends
//! ([`inline_data_length`] does so for the cases the format defines) and
//! continues with [`ContentParser::end_inline_image`].

use strictpdf_core::{BudgetKind, ByteSpan, WorkBudget};

use crate::error::{SyntaxError, SyntaxErrorKind as Kind};
use crate::lexer::{TokenKind, is_whitespace};
use crate::object::{Dictionary, DictionaryEntry, Value, ValueKind};
use crate::parser::{ObjectLimits, Parser};

/// Limits for one content stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContentLimits {
    /// Operands before one operator.
    pub operands: usize,
    /// Limits for each operand value.
    pub object: ObjectLimits,
}

impl Default for ContentLimits {
    fn default() -> Self {
        Self {
            operands: 16_384,
            object: ObjectLimits {
                input_bytes: usize::MAX,
                ..ObjectLimits::default()
            },
        }
    }
}

/// An operator and the operands before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub operator: Vec<u8>,
    pub operator_span: ByteSpan,
    pub operands: Vec<Value>,
    /// From the first operand (or the operator) to the end of the operator.
    pub span: ByteSpan,
}

/// The `BI … ID` part of an inline image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineImageHeader {
    /// `BI` through `ID`.
    pub span: ByteSpan,
    /// The key-value pairs, in order, duplicates kept.
    pub entries: Dictionary,
    /// Where the image data starts: after `ID` and one white-space byte.
    pub data_start: usize,
}

/// One item of a content stream.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum ContentItem {
    Operation(Operation),
    /// The tokenizer waits for [`ContentParser::end_inline_image`].
    InlineImage(InlineImageHeader),
}

/// A streaming content tokenizer.
#[derive(Debug, Clone)]
pub struct ContentParser<'a> {
    input: &'a [u8],
    parser: Parser<'a>,
    limits: ContentLimits,
    /// Set after an inline image header until its end is given.
    waiting: bool,
}

/// `true`, `false` and `null` are operands, every other keyword an operator.
fn is_operator(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Keyword(k) if !matches!(k.as_slice(), b"true" | b"false" | b"null"))
}

impl<'a> ContentParser<'a> {
    pub fn new(input: &'a [u8], limits: ContentLimits) -> Result<Self, SyntaxError> {
        Ok(Self {
            input,
            parser: Parser::new(input, limits.object)?.without_references(),
            limits,
            waiting: false,
        })
    }

    /// The next item, `None` at the end of the stream. Operands left
    /// without an operator at the end are an error.
    pub fn next_item(&mut self) -> Result<Option<ContentItem>, SyntaxError> {
        if self.waiting {
            return Err(SyntaxError::new(
                Kind::UnsupportedSyntax,
                self.parser.position(),
                "inline image data end was not given",
            ));
        }
        let mut operands = Vec::new();
        let mut start = None;
        self.parser.reset_value_count();
        loop {
            let Some(token) = self.parser.next_token()? else {
                if let Some(start) = start {
                    return Err(SyntaxError::new(
                        Kind::InvalidToken,
                        start,
                        "content stream ends with operands without an operator",
                    ));
                }
                return Ok(None);
            };
            if is_operator(&token.kind) {
                let TokenKind::Keyword(operator) = token.kind else {
                    continue;
                };
                if operator == b"BI" {
                    if let Some(start) = start {
                        return Err(SyntaxError::new(
                            Kind::InvalidToken,
                            start,
                            "operands before BI",
                        ));
                    }
                    return self.inline_header(token.span.start).map(|h| {
                        self.waiting = true;
                        Some(ContentItem::InlineImage(h))
                    });
                }
                let begin = start.unwrap_or(token.span.start);
                return Ok(Some(ContentItem::Operation(Operation {
                    operator,
                    operator_span: token.span,
                    operands,
                    span: ByteSpan {
                        start: begin,
                        end: token.span.end,
                    },
                })));
            }
            if operands.len() >= self.limits.operands {
                return Err(SyntaxError::new(
                    Kind::ResourceLimit,
                    token.span.start,
                    "content operand limit exceeded",
                ));
            }
            start.get_or_insert(token.span.start);
            let value = self.parser.parse_token(token)?;
            operands.try_reserve(1).map_err(|_| {
                SyntaxError::allocation(value.span.start, "content operand allocation failed")
            })?;
            operands.push(value);
        }
    }

    fn inline_header(&mut self, start: usize) -> Result<InlineImageHeader, SyntaxError> {
        let mut entries = Vec::new();
        loop {
            let Some(token) = self.parser.next_token()? else {
                return Err(SyntaxError::new(
                    Kind::UnexpectedEnd,
                    self.input.len(),
                    "inline image has no ID",
                ));
            };
            match token.kind {
                TokenKind::Keyword(k) if k == b"ID" => {
                    // §8.9.7: a single white-space character follows ID.
                    let after = token.span.end;
                    if !self.input.get(after).copied().is_some_and(is_whitespace) {
                        return Err(SyntaxError::new(
                            Kind::InvalidToken,
                            after,
                            "ID is not followed by a white-space character",
                        ));
                    }
                    return Ok(InlineImageHeader {
                        span: ByteSpan {
                            start,
                            end: token.span.end,
                        },
                        entries: Dictionary { entries },
                        data_start: after + 1,
                    });
                }
                TokenKind::Name(key) => {
                    if entries.len() >= self.limits.object.dictionary_entries {
                        return Err(SyntaxError::new(
                            Kind::ResourceLimit,
                            token.span.start,
                            "inline image entry limit exceeded",
                        ));
                    }
                    let Some(value_token) = self.parser.next_token()? else {
                        return Err(SyntaxError::new(
                            Kind::UnexpectedEnd,
                            self.input.len(),
                            "inline image entry has no value",
                        ));
                    };
                    if matches!(&value_token.kind, TokenKind::Keyword(k) if k == b"ID") {
                        return Err(SyntaxError::new(
                            Kind::InvalidToken,
                            value_token.span.start,
                            "inline image entry has no value",
                        ));
                    }
                    let value = self.parser.parse_token(value_token)?;
                    entries.push(DictionaryEntry {
                        key,
                        key_span: token.span,
                        value,
                    });
                }
                _ => {
                    return Err(SyntaxError::new(
                        Kind::InvalidDictionaryKey,
                        token.span.start,
                        "inline image key is not a name",
                    ));
                }
            }
        }
    }

    /// Continues after inline image data that ends at `data_end`: white
    /// space may follow, then `EI`, which must end there. Returns the span
    /// of `EI`.
    pub fn end_inline_image(&mut self, data_end: usize) -> Result<ByteSpan, SyntaxError> {
        if !self.waiting {
            return Err(SyntaxError::new(
                Kind::UnsupportedSyntax,
                data_end,
                "no inline image is waiting for its end",
            ));
        }
        self.parser.seek(data_end)?;
        let token = self.parser.next_token()?;
        let Some(token) = token.filter(|t| matches!(&t.kind, TokenKind::Keyword(k) if k == b"EI"))
        else {
            return Err(SyntaxError::new(
                Kind::InvalidToken,
                data_end,
                "EI does not follow the inline image data",
            ));
        };
        self.waiting = false;
        Ok(token.span)
    }
}

/// Why the end of inline image data could not be established.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum InlineDataError {
    /// The header does not allow it to be computed: a filter whose end
    /// StrictPDF cannot find, a named colour space the caller did not
    /// resolve, or missing dimensions.
    Unsupported(&'static str),
    /// The header or the data contradicts ISO 32000-1.
    Invalid(&'static str),
    /// The work budget ran out while looking for the end.
    BudgetExhausted,
}

/// What the caller knows about a named colour space (`/CS /Name`), looked
/// up in the resources of the content stream.
pub type ComponentsLookup<'l> = &'l dyn Fn(&[u8]) -> Option<u32>;

/// The length of the inline image data at `data` (the content stream from
/// the data start on), without searching for `EI`:
///
/// - unfiltered: computed from width, height, bits per component and the
///   number of colour components (§8.9.7, §8.9.5);
/// - `ASCIIHexDecode`, `ASCII85Decode`, `LZWDecode` and `RunLengthDecode`:
///   up to their end-of-data marker;
/// - `FlateDecode`: the extent of the zlib stream;
/// - `DCTDecode`: up to the JPEG end-of-image marker.
///
/// Only the first filter of a chain matters: it delimits the data. A chain
/// that starts with another filter (`CCITTFaxDecode`, whose data need not
/// end in a marker) is [`InlineDataError::Unsupported`].
pub fn inline_data_length(
    header: &InlineImageHeader,
    data: &[u8],
    components: ComponentsLookup<'_>,
    inflate_limit: usize,
    budget: &mut WorkBudget,
) -> Result<usize, InlineDataError> {
    let (length, read) = data_extent(header, data, components, inflate_limit, budget)?;
    let work = u64::try_from(read).unwrap_or(u64::MAX).max(1);
    if budget.charge(BudgetKind::Work, work).is_err() {
        // The work was done: spend what is left so later stages stop too.
        let left = budget.remaining(BudgetKind::Work);
        let _ = budget.charge(BudgetKind::Work, left);
        return Err(InlineDataError::BudgetExhausted);
    }
    length
}

/// The data length and the bytes read to find it. Flate data is inflated
/// into a scratch buffer, capped by the remaining work budget.
fn data_extent(
    header: &InlineImageHeader,
    data: &[u8],
    components: ComponentsLookup<'_>,
    inflate_limit: usize,
    budget: &WorkBudget,
) -> Result<(Result<usize, InlineDataError>, usize), InlineDataError> {
    let get = |long: &[u8], short: &[u8]| {
        let mut found = header
            .entries
            .iter()
            .filter(|e| e.key == long || e.key == short);
        match (found.next(), found.next()) {
            (Some(e), None) => Ok(Some(&e.value)),
            (None, _) => Ok(None),
            (Some(_), Some(_)) => Err(InlineDataError::Invalid("duplicate inline image key")),
        }
    };
    let filters: Vec<&[u8]> = match get(b"Filter", b"F")?.map(|v| &v.kind) {
        None | Some(ValueKind::Null) => Vec::new(),
        Some(ValueKind::Name(name)) => vec![name.as_slice()],
        Some(ValueKind::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_name()
                    .ok_or(InlineDataError::Invalid("filter is not a name"))
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(InlineDataError::Invalid("filter is not a name")),
    };
    let scanned = |end: Option<usize>, detail| match end {
        Some(end) => (Ok(end), end),
        None => (Err(InlineDataError::Invalid(detail)), data.len()),
    };
    Ok(match filters.as_slice() {
        [] => (unfiltered_length(&get, components), 0),
        [b"AHx" | b"ASCIIHexDecode", ..] => scanned(
            strictpdf_filters::ascii_hex::data_end(data).ok(),
            "ASCIIHex data has no end marker",
        ),
        [b"A85" | b"ASCII85Decode", ..] => scanned(
            strictpdf_filters::ascii85::data_end(data).ok(),
            "ASCII85 data has no end marker",
        ),
        [b"Fl" | b"FlateDecode", ..] => {
            let work_left =
                usize::try_from(budget.remaining(BudgetKind::Work)).unwrap_or(usize::MAX);
            let (end, read) =
                strictpdf_filters::flate::prefix_extent(data, inflate_limit, work_left);
            let end = end.map_err(|e| {
                if read > work_left {
                    InlineDataError::BudgetExhausted
                } else if e.is_resource_limit() {
                    InlineDataError::Unsupported("inline image larger than the decode limit")
                } else {
                    InlineDataError::Invalid("inline image Flate data is malformed")
                }
            });
            (end, read)
        }
        [b"LZW" | b"LZWDecode", ..] => {
            let params = match get(b"DecodeParms", b"DP")?.map(|v| (&v.kind, v)) {
                Some((ValueKind::Array(items), _)) => items.first(),
                Some((_, value)) => Some(value),
                None => None,
            };
            let early_change = match crate::lzw_parameters(params) {
                Ok(params) => params.early_change,
                Err(error) if error.is_inconclusive() => {
                    return Err(InlineDataError::Unsupported(error.detail));
                }
                Err(error) => return Err(InlineDataError::Invalid(error.detail)),
            };
            let work_left =
                usize::try_from(budget.remaining(BudgetKind::Work)).unwrap_or(usize::MAX);
            let (end, read) =
                strictpdf_filters::lzw::prefix_extent(data, early_change, inflate_limit, work_left);
            let end = end.map_err(|e| {
                if read > work_left {
                    InlineDataError::BudgetExhausted
                } else if e.is_resource_limit() {
                    InlineDataError::Unsupported("inline image larger than the decode limit")
                } else {
                    InlineDataError::Invalid("inline image LZW data is malformed")
                }
            });
            (end, read)
        }
        [b"RL" | b"RunLengthDecode", ..] => {
            let (end, read) = strictpdf_filters::run_length::prefix_extent(data);
            let end = end
                .map_err(|_| InlineDataError::Invalid("inline image RunLength data is malformed"));
            (end, read)
        }
        [b"DCT" | b"DCTDecode", ..] => {
            // Writers often end `ID` with CR LF, which leaves the LF as the
            // first data byte. JPEG decoders skip bytes before SOI, so white
            // space there does not hide where the data ends.
            let skipped = data.iter().take_while(|b| is_whitespace(**b)).count();
            let (end, read) = strictpdf_filters::dct::data_end(&data[skipped..]);
            let (end, read) = (end.map(|end| end + skipped), read + skipped);
            let end =
                end.map_err(|_| InlineDataError::Invalid("inline image JPEG data is malformed"));
            (end, read)
        }
        _ => (
            Err(InlineDataError::Unsupported(
                "inline image filter whose data end cannot be established",
            )),
            0,
        ),
    })
}

type Getter<'h> = dyn Fn(&[u8], &[u8]) -> Result<Option<&'h Value>, InlineDataError> + 'h;

fn unfiltered_length(
    get: &Getter<'_>,
    components: ComponentsLookup<'_>,
) -> Result<usize, InlineDataError> {
    let number = |long: &[u8], short: &[u8]| -> Result<Option<u64>, InlineDataError> {
        match get(long, short)? {
            None => Ok(None),
            Some(v) => v
                .as_integer()
                .and_then(|n| u64::try_from(n).ok())
                .map(Some)
                .ok_or(InlineDataError::Invalid(
                    "inline image dimension is not a non-negative integer",
                )),
        }
    };
    let width =
        number(b"Width", b"W")?.ok_or(InlineDataError::Invalid("inline image has no width"))?;
    let height =
        number(b"Height", b"H")?.ok_or(InlineDataError::Invalid("inline image has no height"))?;
    let mask = matches!(
        get(b"ImageMask", b"IM")?.map(|v| &v.kind),
        Some(ValueKind::Boolean(true))
    );
    let (bits, colours) = if mask {
        (1, 1)
    } else {
        let bits = number(b"BitsPerComponent", b"BPC")?.ok_or(InlineDataError::Invalid(
            "inline image has no bits per component",
        ))?;
        let colours = match get(b"ColorSpace", b"CS")?.map(|v| &v.kind) {
            Some(ValueKind::Name(name)) => match name.as_slice() {
                b"G" | b"DeviceGray" | b"CalGray" => 1,
                b"RGB" | b"DeviceRGB" | b"CalRGB" => 3,
                b"CMYK" | b"DeviceCMYK" => 4,
                b"I" | b"Indexed" => 1,
                other => u64::from(
                    components(other)
                        .ok_or(InlineDataError::Unsupported("named inline colour space"))?,
                ),
            },
            Some(ValueKind::Array(items))
                if items
                    .first()
                    .and_then(Value::as_name)
                    .is_some_and(|n| n == b"I" || n == b"Indexed") =>
            {
                1
            }
            Some(_) => return Err(InlineDataError::Unsupported("inline colour space form")),
            None => return Err(InlineDataError::Invalid("inline image has no colour space")),
        };
        (bits, colours)
    };
    if !matches!(bits, 1 | 2 | 4 | 8 | 16) {
        return Err(InlineDataError::Invalid("inline image bits per component"));
    }
    width
        .checked_mul(colours)
        .and_then(|n| n.checked_mul(bits))
        .map(|row_bits| row_bits.div_ceil(8))
        .and_then(|row| row.checked_mul(height))
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(InlineDataError::Unsupported("inline image size overflows"))
}
