//! Classic cross-reference sections, trailers and the file footer
//! (ISO 32000-1 §7.5.4, §7.5.5).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use strictpdf_core::{BudgetKind, ByteSpan, ObjRef, WorkBudget};

use crate::error::{SyntaxError, SyntaxErrorKind as Kind};
use crate::lexer::{TokenKind, is_whitespace};
use crate::structure::{ObjectParse, parse_indirect_object};
use crate::{Parser, StructureLimits, Value, ValueKind};

/// The `startxref` / offset / `%%EOF` lines that end a file or revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footer {
    pub startxref: ByteSpan,
    /// The offset line (trimmed).
    pub offset_line: ByteSpan,
    pub eof: ByteSpan,
    /// The byte offset the footer points to.
    pub xref_offset: usize,
}

/// One cross-reference entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Free {
        next: u64,
    },
    InUse {
        offset: usize,
    },
    /// Only produced by cross-reference streams.
    Compressed {
        stream: u32,
        index: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XrefEntry {
    pub object: u32,
    pub generation: u16,
    /// The 20-byte row.
    pub span: ByteSpan,
    pub kind: EntryKind,
}

impl XrefEntry {
    pub fn id(&self) -> ObjRef {
        ObjRef::new(self.object, self.generation)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subsection {
    pub first: u32,
    /// The `first count` line.
    pub header: ByteSpan,
    pub entries: Vec<XrefEntry>,
}

/// A classic `xref` section with its trailer and footer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XrefSection {
    pub footer: Footer,
    /// The `xref` keyword line.
    pub xref: ByteSpan,
    pub subsections: Vec<Subsection>,
    pub trailer_keyword: ByteSpan,
    pub trailer: Value,
    /// From `xref` to the end of the trailer dictionary.
    pub span: ByteSpan,
    /// Non-fatal problems with the trailer and entries (duplicate keys,
    /// `/Size` mismatch, free-list pointers, missing object 0, `/Root` form).
    pub diagnostics: Vec<SyntaxError>,
    /// `/Prev`, when present and a non-negative integer.
    pub prev: Option<u64>,
    /// `/XRefStm` (hybrid-reference files), when present and a non-negative integer.
    pub xref_stm: Option<u64>,
}

impl XrefSection {
    pub fn entries(&self) -> impl Iterator<Item = &XrefEntry> {
        self.subsections.iter().flat_map(|s| s.entries.iter())
    }

    /// True for a section that updates an earlier one.
    pub fn is_update(&self) -> bool {
        self.prev.is_some() || self.xref_stm.is_some()
    }
}

fn fail(kind: Kind, offset: usize, detail: &'static str) -> SyntaxError {
    SyntaxError::new(kind, offset, detail)
}

fn span(start: usize, end: usize) -> ByteSpan {
    ByteSpan::new(start, end).unwrap_or(ByteSpan { start, end: start })
}

fn bytes(input: &[u8], span: ByteSpan) -> &[u8] {
    span.slice(input).unwrap_or_default()
}

fn decimal(digits: &[u8], offset: usize, kind: Kind) -> Result<u64, SyntaxError> {
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(fail(kind, offset, "expected unsigned decimal digits"));
    }
    digits.iter().try_fold(0u64, |n, b| {
        n.checked_mul(10)
            .and_then(|n| n.checked_add(u64::from(b - b'0')))
            .ok_or_else(|| fail(kind, offset, "decimal value overflow"))
    })
}

fn is_eol(byte: u8) -> bool {
    byte == b'\r' || byte == b'\n'
}

/// The line that ends immediately before the line starting at `end`.
fn previous_line(input: &[u8], end: usize, lower: usize) -> Result<ByteSpan, SyntaxError> {
    let at = |i: usize| input.get(i).copied().unwrap_or(0);
    if end <= lower || !is_eol(at(end - 1)) {
        return Err(fail(
            Kind::InvalidEof,
            end,
            "footer lines require line endings",
        ));
    }
    let mut stop = end - 1;
    if at(stop) == b'\n' && stop > lower && at(stop - 1) == b'\r' {
        stop -= 1;
    }
    let mut start = stop;
    while start > lower && !is_eol(at(start - 1)) {
        start -= 1;
    }
    if start == lower && lower != 0 && !is_eol(at(lower - 1)) {
        return Err(fail(
            Kind::ResourceLimit,
            lower,
            "footer search limit exceeded",
        ));
    }
    Ok(span(start, stop))
}

fn trim(input: &[u8], line: ByteSpan) -> ByteSpan {
    let (mut a, mut b) = (line.start, line.end);
    while a < b && input.get(a).copied().is_some_and(is_whitespace) {
        a += 1;
    }
    while b > a && input.get(b - 1).copied().is_some_and(is_whitespace) {
        b -= 1;
    }
    span(a, b)
}

/// Parses the footer at the end of `input`: `startxref`, the offset and
/// `%%EOF`, each on its own line, within the last `limit` bytes.
pub fn parse_footer(input: &[u8], limit: usize) -> Result<Footer, SyntaxError> {
    let lower = input.len().saturating_sub(limit);
    let mut end = input.len();
    while end > lower && input.get(end - 1).copied().is_some_and(is_whitespace) {
        end -= 1;
    }
    if end - lower < 5 || input.get(end - 5..end) != Some(b"%%EOF".as_slice()) {
        return Err(fail(Kind::InvalidEof, end, "missing final EOF marker"));
    }
    let eof = span(end - 5, end);
    if eof.start == 0 || !input.get(eof.start - 1).copied().is_some_and(is_eol) {
        return Err(fail(
            Kind::InvalidEof,
            eof.start,
            "EOF marker must occupy its own line",
        ));
    }
    let raw_offset_line = previous_line(input, eof.start, lower)?;
    let offset_line = trim(input, raw_offset_line);
    let number = decimal(
        bytes(input, offset_line),
        offset_line.start,
        Kind::InvalidStartxref,
    )?;
    let xref_offset = usize::try_from(number)
        .ok()
        .filter(|offset| *offset < input.len())
        .ok_or_else(|| {
            fail(
                Kind::InvalidStartxref,
                offset_line.start,
                "xref offset outside input",
            )
        })?;
    let startxref = trim(input, previous_line(input, raw_offset_line.start, lower)?);
    if bytes(input, startxref) != b"startxref" {
        return Err(fail(
            Kind::MissingStartxref,
            startxref.start,
            "missing startxref line",
        ));
    }
    Ok(Footer {
        startxref,
        offset_line,
        eof,
        xref_offset,
    })
}

/// The footer of an earlier revision, given its `startxref` keyword span.
pub fn parse_historical_footer(
    input: &[u8],
    startxref: ByteSpan,
    xref_offset: usize,
    limit: usize,
) -> Result<Footer, SyntaxError> {
    let found = footer_at(input, startxref, limit)?;
    if found.xref_offset != xref_offset {
        return Err(fail(
            Kind::InvalidEof,
            startxref.start,
            "historical ending does not identify its xref section",
        ));
    }
    Ok(found)
}

/// The three footer lines that start with the `startxref` keyword at
/// `startxref`, whatever offset they name.
fn footer_at(input: &[u8], startxref: ByteSpan, limit: usize) -> Result<Footer, SyntaxError> {
    let (_, number_start) = line(input, startxref.start, limit)?;
    let (_, eof_start) = line(input, number_start, limit)?;
    let (eof_line, _) = line(input, eof_start, limit)?;
    let found = parse_footer(input.get(..eof_line.end).unwrap_or_default(), limit)?;
    if found.startxref != startxref {
        return Err(fail(
            Kind::InvalidEof,
            startxref.start,
            "historical ending does not identify its xref section",
        ));
    }
    Ok(found)
}

/// Which footer must follow a cross-reference section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ending {
    /// The file's final footer.
    Final(Footer),
    /// The section's own footer, naming `xref_offset`: the section itself,
    /// or the first-page section for the main section of a linearized file.
    Own { xref_offset: usize },
    /// The first-page section of a linearized file (ISO 32000-1 Annex F):
    /// its own footer, naming 0 or the section itself.
    FirstPage,
}

impl Ending {
    /// The footer whose `startxref` keyword is at `startxref`, for the
    /// section at `section`. `final_mismatch` is the detail reported when the
    /// final footer was expected and another `startxref` follows.
    pub(crate) fn footer(
        self,
        input: &[u8],
        startxref: ByteSpan,
        section: usize,
        limit: usize,
        final_mismatch: &'static str,
    ) -> Result<Footer, SyntaxError> {
        match self {
            Ending::Final(footer) if footer.startxref == startxref => Ok(footer),
            Ending::Final(_) => Err(fail(Kind::InvalidEof, startxref.start, final_mismatch)),
            Ending::Own { xref_offset } => {
                parse_historical_footer(input, startxref, xref_offset, limit)
            }
            Ending::FirstPage => {
                let found = footer_at(input, startxref, limit)?;
                if found.xref_offset != 0 && found.xref_offset != section {
                    return Err(fail(
                        Kind::InvalidEof,
                        startxref.start,
                        "first-page ending names neither 0 nor its own xref section",
                    ));
                }
                Ok(found)
            }
        }
    }
}

/// One line starting at `pos`, and the offset after its EOL.
fn line(input: &[u8], pos: usize, max: usize) -> Result<(ByteSpan, usize), SyntaxError> {
    let mut end = pos;
    while let Some(&byte) = input.get(end) {
        if is_eol(byte) {
            break;
        }
        if end - pos >= max {
            return Err(fail(Kind::ResourceLimit, pos, "xref line limit exceeded"));
        }
        end += 1;
    }
    let Some(&eol) = input.get(end) else {
        return Err(fail(Kind::TruncatedXref, pos, "unterminated xref line"));
    };
    let mut next = end + 1;
    if eol == b'\r' && input.get(next) == Some(&b'\n') {
        next += 1;
    }
    Ok((span(pos, end), next))
}

/// One fixed-width 20-byte entry (§7.5.4).
fn parse_entry(input: &[u8], pos: usize, object: u32) -> Result<XrefEntry, SyntaxError> {
    let Some(row) = pos.checked_add(20).and_then(|end| input.get(pos..end)) else {
        return Err(fail(Kind::TruncatedXref, pos, "truncated xref entry"));
    };
    let field = |range: std::ops::Range<usize>| row.get(range).unwrap_or_default();
    if row.get(10) != Some(&b' ')
        || row.get(16) != Some(&b' ')
        || !matches!(field(18..20), b" \n" | b" \r" | b"\r\n")
    {
        return Err(fail(
            Kind::InvalidXrefEntry,
            pos,
            "invalid fixed-width entry separators",
        ));
    }
    let first = decimal(field(0..10), pos, Kind::InvalidXrefEntry)?;
    let generation = decimal(field(11..16), pos + 11, Kind::InvalidXrefEntry)?;
    let generation = u16::try_from(generation)
        .map_err(|_| fail(Kind::InvalidXrefEntry, pos + 11, "generation exceeds 65535"))?;
    let kind = match row.get(17) {
        Some(b'f') => EntryKind::Free { next: first },
        Some(b'n') if object == 0 || generation == u16::MAX => {
            return Err(fail(
                Kind::InvalidInUseEntry,
                pos,
                "invalid in-use identity",
            ));
        }
        Some(b'n') => {
            let offset = usize::try_from(first)
                .ok()
                .filter(|offset| *offset < input.len())
                .ok_or_else(|| {
                    fail(
                        Kind::InvalidObjectOffset,
                        pos,
                        "object offset outside input",
                    )
                })?;
            EntryKind::InUse { offset }
        }
        _ => {
            return Err(fail(
                Kind::InvalidXrefEntry,
                pos + 17,
                "invalid xref status",
            ));
        }
    };
    if object == 0 && generation != u16::MAX {
        return Err(fail(
            Kind::InvalidFreeEntry,
            pos,
            "object zero must have generation 65535",
        ));
    }
    Ok(XrefEntry {
        object,
        generation,
        span: span(pos, pos + 20),
        kind,
    })
}

/// Parses the classic xref section at `offset`, its trailer and the footer
/// that follows it. `expected_footer` is the file's final footer when this
/// is the newest section; earlier sections have their own historical footer.
pub fn parse_xref_section(
    input: &[u8],
    offset: usize,
    expected_footer: Option<Footer>,
    limits: StructureLimits,
) -> Result<XrefSection, SyntaxError> {
    let ending = match expected_footer {
        Some(footer) => Ending::Final(footer),
        None => Ending::Own {
            xref_offset: offset,
        },
    };
    parse_section(input, offset, ending, true, limits)
}

/// As [`parse_xref_section`], with the footer that must follow given by
/// `ending`. `root_required` is false only for the main section of a
/// linearized file, whose trailer may leave `/Root` to the first-page
/// trailer (ISO 32000-1 Annex F).
pub(crate) fn parse_section(
    input: &[u8],
    offset: usize,
    ending: Ending,
    root_required: bool,
    limits: StructureLimits,
) -> Result<XrefSection, SyntaxError> {
    let mut parser = Parser::over_file(input, limits.object);
    let Some(&first_byte) = input.get(offset) else {
        return Err(fail(
            Kind::InvalidOffset,
            offset,
            "xref offset outside input",
        ));
    };
    if first_byte.is_ascii_digit() {
        return Err(fail(
            Kind::UnsupportedSyntax,
            offset,
            "offset points to an object, not a classic xref table",
        ));
    }
    let section_bytes = limits.xref_section_bytes;
    let (xref_line, mut pos) = line(input, offset, section_bytes)?;
    let keyword_line = bytes(input, xref_line);
    if keyword_line != b"xref" {
        if keyword_line.len() > 4
            && keyword_line.starts_with(b"xref")
            && keyword_line.get(4).copied().is_some_and(is_whitespace)
        {
            return Err(fail(
                Kind::XrefKeywordEol,
                offset + 4,
                "xref keyword is followed by white space other than one EOL marker",
            ));
        }
        return Err(fail(
            Kind::MissingXref,
            offset,
            "offset does not point to a classic xref line",
        ));
    }
    let mut subsections = Vec::new();
    let mut seen = HashSet::new();
    let mut total = 0usize;
    loop {
        if pos.saturating_sub(offset) > section_bytes {
            return Err(fail(
                Kind::ResourceLimit,
                pos,
                "xref section size limit exceeded",
            ));
        }
        let rest = input.get(pos..).unwrap_or_default();
        if rest.starts_with(b"trailer")
            && rest.get(7).is_some_and(|b| is_whitespace(*b) || *b == b'<')
        {
            break;
        }
        let (header, next) = line(input, pos, section_bytes.saturating_sub(pos - offset))?;
        let text = bytes(input, header);
        // White-space-only lines may separate subsections and the trailer.
        if text.iter().all(|b| is_whitespace(*b)) {
            pos = next;
            continue;
        }
        if subsections.len() >= limits.xref_subsections {
            return Err(fail(
                Kind::ResourceLimit,
                pos,
                "xref subsection limit exceeded",
            ));
        }
        if text == b"startxref" {
            return Err(fail(Kind::MissingTrailer, pos, "xref trailer is missing"));
        }
        let Some(separator) = text.iter().position(|b| *b == b' ') else {
            return Err(fail(
                Kind::InvalidSubsection,
                pos,
                "subsection requires two numbers separated by a space",
            ));
        };
        let (first, count) = text.split_at(separator);
        let first = decimal(first, pos, Kind::InvalidSubsection)?;
        let count = decimal(
            count.get(1..).unwrap_or_default(),
            pos + separator + 1,
            Kind::InvalidSubsection,
        )?;
        if count == 0 {
            return Err(fail(
                Kind::UnsupportedSyntax,
                pos,
                "zero-entry subsection is not supported",
            ));
        }
        let last = first.checked_add(count - 1).ok_or_else(|| {
            fail(
                Kind::InvalidXrefRange,
                pos,
                "subsection object range overflow",
            )
        })?;
        if last > u64::from(limits.object_number) {
            return Err(fail(
                Kind::ResourceLimit,
                pos,
                "object number limit exceeded",
            ));
        }
        // Both fit in u32: last <= object_number <= u32::MAX.
        let (first, count) = (first as u32, count as usize);
        total = total
            .checked_add(count)
            .filter(|n| *n <= limits.xref_entries)
            .ok_or_else(|| fail(Kind::ResourceLimit, pos, "xref entry limit exceeded"))?;
        let entries_end = count
            .checked_mul(20)
            .and_then(|n| next.checked_add(n))
            .filter(|n| *n <= input.len())
            .ok_or_else(|| fail(Kind::TruncatedXref, next, "truncated subsection entries"))?;
        if entries_end.saturating_sub(offset) > section_bytes {
            return Err(fail(
                Kind::ResourceLimit,
                next,
                "xref section size limit exceeded",
            ));
        }
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(count)
            .map_err(|_| SyntaxError::allocation(pos, "xref entry allocation failed"))?;
        pos = next;
        for object in first..=last as u32 {
            if !seen.insert(object) {
                return Err(fail(
                    Kind::OverlappingSubsections,
                    pos,
                    "duplicate object number in xref section",
                ));
            }
            entries.push(parse_entry(input, pos, object)?);
            pos += 20;
        }
        subsections.push(Subsection {
            first,
            header,
            entries,
        });
    }
    if subsections.is_empty() {
        return Err(fail(
            Kind::InvalidSubsection,
            pos,
            "xref has no subsections",
        ));
    }

    parser.seek(pos)?;
    let trailer_keyword = parser
        .next_token()?
        .filter(|t| matches!(&t.kind, TokenKind::Keyword(k) if k == b"trailer"))
        .filter(|t| t.span.start == pos)
        .ok_or_else(|| fail(Kind::MissingTrailer, pos, "expected trailer keyword"))?;
    let trailer = parser
        .next_value()?
        .ok_or_else(|| fail(Kind::InvalidTrailer, pos, "missing trailer dictionary"))?;
    if trailer.as_dictionary().is_none() {
        return Err(fail(
            Kind::InvalidTrailer,
            trailer.span.start,
            "trailer must be a dictionary",
        ));
    }
    if trailer.span.len() > limits.trailer_bytes || trailer.span.end - offset > section_bytes {
        return Err(fail(
            Kind::ResourceLimit,
            trailer.span.start,
            "trailer or xref section size limit exceeded",
        ));
    }
    let following = parser.next_token()?.ok_or_else(|| {
        fail(
            Kind::MissingStartxref,
            trailer.span.end,
            "missing startxref",
        )
    })?;
    if !matches!(&following.kind, TokenKind::Keyword(k) if k == b"startxref") {
        return Err(fail(
            Kind::InvalidEof,
            following.span.start,
            "trailer does not lead to startxref",
        ));
    }
    let footer = ending.footer(
        input,
        following.span,
        offset,
        limits.footer_bytes,
        "trailer does not lead to final startxref",
    )?;
    let mut section = XrefSection {
        footer,
        xref: xref_line,
        subsections,
        trailer_keyword: trailer_keyword.span,
        span: span(offset, trailer.span.end),
        trailer,
        diagnostics: Vec::new(),
        prev: None,
        xref_stm: None,
    };
    inspect_trailer(&mut section, root_required);
    Ok(section)
}

/// Parses the newest classic section of a file: footer, then the section it
/// points to.
pub fn parse_final_xref_section(
    input: &[u8],
    limits: StructureLimits,
) -> Result<XrefSection, SyntaxError> {
    let footer = parse_footer(input, limits.footer_bytes)?;
    parse_xref_section(input, footer.xref_offset, Some(footer), limits)
}

fn non_negative(value: &Value) -> Option<u64> {
    match &value.kind {
        ValueKind::Integer(number) => crate::structure::unsigned(number.spelling()).ok(),
        _ => None,
    }
}

/// Records trailer and entry facts that do not stop parsing.
fn inspect_trailer(section: &mut XrefSection, root_required: bool) {
    let Some(dictionary) = section.trailer.as_dictionary() else {
        return;
    };
    let mut diagnostics = Vec::new();
    let mut keys = BTreeSet::new();
    for entry in dictionary.iter() {
        if !keys.insert(entry.key.as_slice()) {
            diagnostics.push(fail(
                Kind::DuplicateTrailerKey,
                entry.key_span.start,
                "duplicate trailer key",
            ));
        }
        if entry.key == b"Root" && !matches!(entry.value.kind, ValueKind::Reference(_)) {
            diagnostics.push(fail(
                Kind::InvalidRoot,
                entry.value.span.start,
                "Root must be an indirect reference",
            ));
        }
    }
    let prev = dictionary.get(b"Prev").unique().and_then(non_negative);
    let xref_stm = dictionary.get(b"XRefStm").unique().and_then(non_negative);
    let update = keys.contains(b"Prev".as_slice()) || keys.contains(b"XRefStm".as_slice());
    if root_required && !update && !keys.contains(b"Root".as_slice()) {
        diagnostics.push(fail(
            Kind::InvalidRoot,
            section.trailer.span.start,
            "missing Root",
        ));
    }
    let size = dictionary
        .iter()
        .find(|e| e.key == b"Size")
        .and_then(|e| non_negative(&e.value));
    let max = section
        .entries()
        .map(|e| u64::from(e.object))
        .max()
        .unwrap_or(0);
    // An update section need not list every object, so only require Size > max.
    let size_ok = size.is_some_and(|size| if update { size > max } else { size == max + 1 });
    if !size_ok {
        diagnostics.push(fail(
            Kind::InvalidSize,
            section.trailer.span.start,
            "Size must be one more than the highest indexed object",
        ));
    }
    if let Some(size) = size {
        for entry in section.entries() {
            if let EntryKind::Free { next } = entry.kind
                && next >= size
            {
                diagnostics.push(fail(
                    Kind::InvalidFreeEntry,
                    entry.span.start,
                    "free-list pointer is outside Size",
                ));
            }
        }
    }
    if !section.entries().any(|e| e.object == 0) && !update {
        diagnostics.push(fail(
            Kind::InvalidFreeEntry,
            section.xref.start,
            "object zero is absent",
        ));
    }
    section.diagnostics = diagnostics;
    section.prev = prev;
    section.xref_stm = xref_stm;
}

/// What parsing the object at an entry's offset established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryCheck {
    Free,
    /// An object with the expected number and generation parses there.
    Verified {
        span: ByteSpan,
    },
    /// The object needs an indirect `/Length` or is compressed; not yet known.
    Incomplete,
    Failed(SyntaxError),
}

/// Parses the object at every in-use offset and checks number, generation,
/// that it ends before the xref section, and that objects do not overlap.
///
/// Charges `budget` the bytes each parse actually read (stream data is
/// skipped, not read) and one unit per entry, after each entry. A parse is
/// bounded by [`StructureLimits::object_bytes`], so a run stops within one
/// object of the budget; it then fails with [`Kind::ResourceLimit`].
pub fn verify_entries(
    input: &[u8],
    section: &XrefSection,
    limits: StructureLimits,
    budget: &mut WorkBudget,
) -> Result<Vec<(ObjRef, EntryCheck)>, SyntaxError> {
    let mut checks = Vec::new();
    let mut ranges = BTreeMap::new();
    for entry in section.entries() {
        let (check, read) = match entry.kind {
            EntryKind::Free { .. } => (EntryCheck::Free, 0),
            EntryKind::Compressed { .. } => (EntryCheck::Incomplete, 0),
            EntryKind::InUse { offset } => check_entry(input, entry, offset, limits, &mut ranges),
        };
        let work = u64::try_from(read).unwrap_or(u64::MAX).saturating_add(1);
        if budget.charge(BudgetKind::Work, work).is_err() {
            return Err(fail(
                Kind::ResourceLimit,
                entry.span.start,
                "work budget exhausted during object verification",
            ));
        }
        checks.push((entry.id(), check));
    }
    let mut overlapping = HashSet::new();
    let mut furthest = 0;
    for (start, range) in &ranges {
        if *start < furthest {
            overlapping.insert(*start);
        }
        furthest = furthest.max(range.end);
    }
    for (_, check) in &mut checks {
        if let EntryCheck::Verified { span } = *check {
            if span.end > section.xref.start {
                *check = EntryCheck::Failed(fail(
                    Kind::InvalidObjectOffset,
                    span.start,
                    "object overlaps or follows xref",
                ));
            } else if overlapping.contains(&span.start) {
                *check = EntryCheck::Failed(fail(
                    Kind::InvalidObjectOffset,
                    span.start,
                    "object starts inside another indexed object",
                ));
            }
        }
    }
    Ok(checks)
}

/// Parses one in-use entry's object. Returns the check and the bytes the
/// parse read: up to the error, or the whole object without stream data.
fn check_entry(
    input: &[u8],
    entry: &XrefEntry,
    offset: usize,
    limits: StructureLimits,
    ranges: &mut BTreeMap<usize, ByteSpan>,
) -> (EntryCheck, usize) {
    let parsed = match parse_indirect_object(input, offset, limits) {
        Err(error) => {
            let read = error.offset.saturating_sub(offset).saturating_add(1);
            return (EntryCheck::Failed(error), read);
        }
        Ok(parsed) => parsed,
    };
    let (id, object_span, read) = match &parsed {
        ObjectParse::Complete(o) => {
            let data = o.stream.as_ref().map_or(0, |s| s.data.len());
            (o.id, Some(o.span), o.span.len() - data)
        }
        ObjectParse::NeedsLength { id, data_start, .. } => {
            (*id, None, data_start.saturating_sub(offset))
        }
    };
    let check = if id.num != entry.object {
        EntryCheck::Failed(fail(
            Kind::ObjectNumberMismatch,
            offset,
            "object number differs from xref entry",
        ))
    } else if id.generation != entry.generation {
        EntryCheck::Failed(fail(
            Kind::GenerationMismatch,
            offset,
            "generation differs from xref entry",
        ))
    } else if let Some(object_span) = object_span {
        ranges.insert(object_span.start, object_span);
        EntryCheck::Verified { span: object_span }
    } else {
        EntryCheck::Incomplete
    };
    (check, read)
}
