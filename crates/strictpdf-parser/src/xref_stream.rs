//! Cross-reference streams (ISO 32000-1 §7.5.8).

use strictpdf_core::{ByteSpan, ObjRef, WorkBudget};

use crate::decode::{decode_stream, field, non_negative, require_unique_keys};
use crate::error::{SyntaxError, SyntaxErrorKind as Kind};
use crate::structure::{ObjectParse, parse_indirect_object};
use crate::xref::{EntryKind, XrefEntry};
use crate::{Dictionary, IndirectObject, StructureLimits, Value};

/// A parsed and decoded cross-reference stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XrefStream {
    /// The stream object itself; its dictionary doubles as the trailer.
    pub object: IndirectObject,
    pub size: u32,
    /// `/W`: byte widths of the type, second and third fields.
    pub widths: [usize; 3],
    /// `/Index` as `(first, count)` pairs in file order; `[(0, Size)]` when absent.
    pub index: Vec<(u32, u32)>,
    /// Entries in row order. For unfiltered data each entry's span is its
    /// row in the file; for filtered data it is the whole (encoded) stream
    /// data, because rows have no exact position in the file.
    pub entries: Vec<XrefEntry>,
    /// True when the data was decoded through a filter.
    pub filtered: bool,
    /// `/Prev`, the offset of the previous cross-reference section.
    pub prev: Option<u64>,
    /// `/Root`. Always present for a primary xref stream; a hybrid-reference
    /// companion stream and the main stream of a linearized file may omit it.
    pub root: Option<ObjRef>,
}

impl XrefStream {
    /// The stream dictionary, which serves as the trailer.
    pub fn dictionary(&self) -> &Dictionary {
        // Established during parsing.
        static EMPTY: Dictionary = Dictionary {
            entries: Vec::new(),
        };
        self.object.body.as_dictionary().unwrap_or(&EMPTY)
    }

    /// True for a section that updates an earlier one.
    pub fn is_update(&self) -> bool {
        self.prev.is_some()
    }
}

fn fail(kind: Kind, offset: usize, detail: &'static str) -> SyntaxError {
    SyntaxError::new(kind, offset, detail)
}

fn required<'d>(
    dictionary: &'d Dictionary,
    key: &[u8],
    offset: usize,
    kind: Kind,
    detail: &'static str,
) -> Result<&'d Value, SyntaxError> {
    field(dictionary, key).ok_or_else(|| fail(kind, offset, detail))
}

/// Big-endian unsigned field of at most eight bytes.
fn read_field(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |value, byte| (value << 8) | u64::from(*byte))
}

fn widths(value: &Value) -> Result<[usize; 3], SyntaxError> {
    let Some(items) = value.as_array() else {
        return Err(fail(
            Kind::InvalidWidths,
            value.span.start,
            "xref W must be an array",
        ));
    };
    let [a, b, c] = items else {
        return Err(fail(
            Kind::InvalidWidths,
            value.span.start,
            "xref W requires three widths",
        ));
    };
    let mut widths = [0usize; 3];
    for (slot, item) in widths.iter_mut().zip([a, b, c]) {
        let width = non_negative(item, Kind::InvalidWidths)?;
        if width > 8 {
            return Err(fail(
                Kind::UnsupportedSyntax,
                item.span.start,
                "xref field width exceeds eight bytes",
            ));
        }
        *slot = width as usize;
    }
    Ok(widths)
}

/// `/Index` pairs in file order, checked against `/Size` and the limits.
fn index(
    value: Option<&Value>,
    size: u32,
    fallback_offset: usize,
    limits: StructureLimits,
) -> Result<(Vec<(u32, u32)>, usize), SyntaxError> {
    let (pairs, offset) = match value {
        None => (vec![(0, size)], fallback_offset),
        Some(value) => {
            let offset = value.span.start;
            let Some(items) = value.as_array() else {
                return Err(fail(
                    Kind::InvalidIndex,
                    offset,
                    "xref Index must be an array",
                ));
            };
            if items.is_empty() || items.len() % 2 != 0 {
                return Err(fail(
                    Kind::InvalidIndex,
                    offset,
                    "xref Index requires start/count pairs",
                ));
            }
            if items.len() / 2 > limits.xref_subsections {
                return Err(fail(
                    Kind::ResourceLimit,
                    offset,
                    "xref Index range limit exceeded",
                ));
            }
            let mut pairs = Vec::new();
            pairs
                .try_reserve_exact(items.len() / 2)
                .map_err(|_| SyntaxError::allocation(offset, "xref Index allocation failed"))?;
            for [first, count] in items.as_chunks::<2>().0 {
                let first = non_negative(first, Kind::InvalidIndex)?;
                let count = non_negative(count, Kind::InvalidIndex)?;
                let end = first.checked_add(count);
                if end.is_none_or(|end| end > u64::from(size)) {
                    return Err(fail(
                        Kind::InvalidIndex,
                        offset,
                        "xref Index range is out-of-range of Size",
                    ));
                }
                // Both fit in u32 because first + count <= Size.
                pairs.push((first as u32, count as u32));
            }
            (pairs, offset)
        }
    };
    let mut sorted = pairs.clone();
    sorted.sort_unstable();
    let mut previous_end = 0u64;
    let mut total = 0usize;
    for &(first, count) in &sorted {
        if count == 0 {
            return Err(fail(
                Kind::UnsupportedSyntax,
                offset,
                "empty xref Index range is unsupported",
            ));
        }
        let (first, count) = (u64::from(first), u64::from(count));
        if first < previous_end {
            return Err(fail(
                Kind::InvalidIndex,
                offset,
                "xref Index ranges are overlapping",
            ));
        }
        previous_end = first + count;
        if previous_end - 1 > u64::from(limits.object_number) {
            return Err(fail(
                Kind::ResourceLimit,
                offset,
                "xref object number limit exceeded",
            ));
        }
        total = usize::try_from(count)
            .ok()
            .and_then(|count| total.checked_add(count))
            .filter(|total| *total <= limits.xref_entries)
            .ok_or_else(|| {
                fail(
                    Kind::ResourceLimit,
                    offset,
                    "xref entry count limit exceeded",
                )
            })?;
    }
    Ok((pairs, total))
}

/// Parses the cross-reference stream whose object starts exactly at
/// `offset`, decodes it and checks every entry.
///
/// Rejected rather than guessed: an indirect `/Length`, `/XRefStm` inside an
/// xref stream, filters other than a single `FlateDecode`, empty `/Index`
/// ranges, and entry types other than 0, 1 and 2.
pub fn parse_xref_stream(
    input: &[u8],
    offset: usize,
    limits: StructureLimits,
    budget: &mut WorkBudget,
) -> Result<XrefStream, SyntaxError> {
    parse(input, offset, limits, false, budget)
}

/// As [`parse_xref_stream`], for the stream a classic trailer names in
/// `/XRefStm` (hybrid-reference files, §7.5.8.4). Such a stream only
/// supplements the classic section, so `/Root` may be absent.
pub fn parse_companion_xref_stream(
    input: &[u8],
    offset: usize,
    limits: StructureLimits,
    budget: &mut WorkBudget,
) -> Result<XrefStream, SyntaxError> {
    parse(input, offset, limits, true, budget)
}

/// As [`parse_xref_stream`], for the main section of a linearized file,
/// whose `/Root` may be left to the first-page section (ISO 32000-1 Annex F).
pub(crate) fn parse_main_xref_stream(
    input: &[u8],
    offset: usize,
    limits: StructureLimits,
    budget: &mut WorkBudget,
) -> Result<XrefStream, SyntaxError> {
    parse(input, offset, limits, true, budget)
}

fn parse(
    input: &[u8],
    offset: usize,
    limits: StructureLimits,
    root_optional: bool,
    budget: &mut WorkBudget,
) -> Result<XrefStream, SyntaxError> {
    let object = match parse_indirect_object(input, offset, limits)? {
        ObjectParse::Complete(object) => object,
        ObjectParse::NeedsLength { .. } => {
            return Err(fail(
                Kind::UnsupportedSyntax,
                offset,
                "indirect xref stream length is unsupported",
            ));
        }
    };
    SyntaxError::charge(budget, object.parsed_bytes(), offset)?;
    let Some(dict) = object.body.as_dictionary() else {
        return Err(fail(
            Kind::InvalidXrefStream,
            offset,
            "xref object body is not a dictionary",
        ));
    };
    let Some(stream) = &object.stream else {
        return Err(fail(
            Kind::InvalidXrefStream,
            offset,
            "xref object is not a stream",
        ));
    };
    let data_span = stream.data;
    require_unique_keys(dict, "duplicate xref stream dictionary key")?;

    let kind = required(
        dict,
        b"Type",
        offset,
        Kind::InvalidXrefStream,
        "missing xref Type",
    )?;
    if kind.as_name() != Some(b"XRef") {
        return Err(fail(
            Kind::InvalidXrefStream,
            kind.span.start,
            "xref Type must be /XRef",
        ));
    }
    if let Some(value) = field(dict, b"XRefStm") {
        return Err(fail(
            Kind::UnsupportedSyntax,
            value.span.start,
            "XRefStm inside an xref stream (hybrid structure) is unsupported",
        ));
    }
    let prev = field(dict, b"Prev")
        .map(|value| non_negative(value, Kind::InvalidTrailer))
        .transpose()?;
    let root = match field(dict, b"Root") {
        None if root_optional => None,
        None => return Err(fail(Kind::InvalidRoot, offset, "missing xref Root")),
        Some(root) => Some(root.as_reference().ok_or_else(|| {
            fail(
                Kind::InvalidRoot,
                root.span.start,
                "xref Root must be an indirect reference",
            )
        })?),
    };
    let size_value = required(
        dict,
        b"Size",
        offset,
        Kind::InvalidSize,
        "missing xref Size",
    )?;
    let size = non_negative(size_value, Kind::InvalidSize)?;
    if size == 0 {
        return Err(fail(
            Kind::InvalidSize,
            size_value.span.start,
            "xref Size must be positive",
        ));
    }
    if size > limits.xref_entries as u64 || size - 1 > u64::from(limits.object_number) {
        return Err(fail(
            Kind::ResourceLimit,
            size_value.span.start,
            "xref Size exceeds configured object limit",
        ));
    }
    let size = u32::try_from(size).map_err(|_| {
        fail(
            Kind::ResourceLimit,
            size_value.span.start,
            "xref Size exceeds object number range",
        )
    })?;
    let w = required(dict, b"W", offset, Kind::InvalidWidths, "missing xref W")?;
    let widths = widths(w)?;
    let row_width: usize = widths.iter().sum();
    let (index, total) = index(field(dict, b"Index"), size, size_value.span.start, limits)?;
    let expected = total
        .checked_mul(row_width)
        .filter(|bytes| *bytes <= limits.xref_section_bytes)
        .ok_or_else(|| {
            fail(
                Kind::ResourceLimit,
                data_span.start,
                "xref decoded byte limit exceeded",
            )
        })?;

    let decoded = decode_stream(input, &object, dict, limits.xref_section_bytes, budget)?;
    let filtered = matches!(decoded, std::borrow::Cow::Owned(_));
    let data = decoded.as_ref();
    if data.len() != expected {
        return Err(fail(
            Kind::InvalidXrefStreamLength,
            data_span.start,
            if data.len() < expected {
                "truncated xref stream entries"
            } else {
                "excess xref stream data"
            },
        ));
    }

    let mut entries = Vec::new();
    entries
        .try_reserve_exact(total)
        .map_err(|_| SyntaxError::allocation(data_span.start, "xref entry allocation failed"))?;
    let mut rows = data.chunks_exact(row_width.max(1));
    for &(first, count) in &index {
        for number in first..first + count {
            let row_index = entries.len();
            let row = if row_width == 0 {
                &[][..]
            } else {
                rows.next().unwrap_or_default()
            };
            let row_start = data_span.start + row_index * row_width;
            let span = if filtered {
                data_span
            } else {
                ByteSpan::new(row_start, row_start + row_width).unwrap_or(data_span)
            };
            let at = span.start;
            let (type_bytes, rest) = row.split_at(widths[0].min(row.len()));
            let (second, third) = rest.split_at(widths[1].min(rest.len()));
            // A zero-width type field defaults to type 1 (§7.5.8.2, Table 17).
            let entry_type = if widths[0] == 0 {
                1
            } else {
                read_field(type_bytes)
            };
            let (second, third) = (read_field(second), read_field(third));
            let (generation, kind) = match entry_type {
                0 => {
                    // A zero-width third field leaves the generation out
                    // (§7.5.8.2); object 0 then takes its usual 65535. So
                    // does a one-byte field, which cannot hold 65535 (Adobe
                    // writes 0 there in linearized files).
                    let third = match (widths[2], number) {
                        (0 | 1, 0) => u64::from(u16::MAX),
                        _ => third,
                    };
                    if second >= u64::from(size)
                        || third > u64::from(u16::MAX)
                        || (number == 0 && third != u64::from(u16::MAX))
                    {
                        return Err(fail(Kind::InvalidFreeEntry, at, "invalid xref free entry"));
                    }
                    (third as u16, EntryKind::Free { next: second })
                }
                1 => {
                    if number == 0 || third >= u64::from(u16::MAX) {
                        return Err(fail(
                            Kind::InvalidInUseEntry,
                            at,
                            "invalid xref in-use identity",
                        ));
                    }
                    if third > u64::from(limits.generation) {
                        return Err(fail(
                            Kind::ResourceLimit,
                            at,
                            "generation number limit exceeded",
                        ));
                    }
                    let target = usize::try_from(second)
                        .ok()
                        .filter(|target| *target < input.len())
                        .ok_or_else(|| {
                            fail(
                                Kind::InvalidObjectOffset,
                                at,
                                "xref object offset outside input",
                            )
                        })?;
                    (third as u16, EntryKind::InUse { offset: target })
                }
                2 => {
                    if number == 0 || second == 0 || second >= u64::from(size) {
                        return Err(fail(
                            Kind::InvalidXrefEntry,
                            at,
                            "invalid compressed object stream number",
                        ));
                    }
                    (
                        0,
                        EntryKind::Compressed {
                            stream: second as u32,
                            index: third,
                        },
                    )
                }
                _ => {
                    return Err(fail(
                        Kind::UnsupportedSyntax,
                        at,
                        "unsupported xref entry type",
                    ));
                }
            };
            entries.push(XrefEntry {
                object: number,
                generation,
                span,
                kind,
            });
        }
    }

    // ISO 32000-1 §7.5.8 does not require an xref stream to list itself
    // (a companion stream is often listed by the classic table instead),
    // so only a present self entry is checked. `startxref` already locates
    // the stream.
    let own = entries.iter().find(|entry| entry.object == object.id.num);
    let own_ok = match own {
        None => true,
        Some(entry) => {
            entry.generation == object.id.generation && entry.kind == EntryKind::InUse { offset }
        }
    };
    if !own_ok {
        return Err(fail(
            Kind::InvalidXrefStreamIdentity,
            offset,
            "xref stream self entry is missing or incorrect",
        ));
    }
    Ok(XrefStream {
        size,
        widths,
        index,
        entries,
        filtered,
        prev,
        root,
        object,
    })
}
