//! Incremental revisions (ISO 32000-1 §7.5.6) and the physical inventory:
//! which bytes of the file belong to which structure.
//!
//! [`parse_revisions`] follows the `/Prev` chain from the final footer back
//! to the first section. [`build_inventory`] then proves, revision by
//! revision, that every byte is the header, an object some cross-reference
//! entry points to, a cross-reference section, a trailer, a footer, white
//! space or a comment. Nothing is found by scanning for keywords: every
//! structure is reached through an offset the file itself declares.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use strictpdf_core::{ByteSpan, ObjRef, RetainedCharge, WorkBudget};

use crate::error::{SyntaxError, SyntaxErrorKind as Kind};
use crate::lexer::{TokenKind, is_whitespace};
use crate::object_stream::{CompressedObject, parse_object_stream};
use crate::structure::{ObjectParse, parse_indirect_object, parse_indirect_object_with_length};
use crate::xref::{Ending, EntryKind, Footer, XrefEntry, XrefSection, parse_footer, parse_section};
use crate::xref_stream::{
    XrefStream, parse_companion_xref_stream, parse_main_xref_stream, parse_xref_stream,
};
use crate::{
    Dictionary, Header, IndirectObject, Parser, StructureLimits, Value, ValueKind, parse_header,
};

/// The cross-reference section of one revision.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum Section {
    /// A classic `xref` table with its trailer.
    Classic(XrefSection),
    /// A cross-reference stream; its dictionary is the trailer.
    Stream(XrefStream),
}

/// One revision: a cross-reference section, its footer, and the bytes it owns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    /// 0 for the original file, increasing with each update.
    pub index: usize,
    /// The bytes this revision adds: from the end of the previous revision's
    /// `%%EOF` (or the start of the file) to the end of its own `%%EOF`; the
    /// last revision extends to the end of the input.
    pub span: ByteSpan,
    /// The section the footer names. In a linearized file's first revision,
    /// the first-page section.
    pub section: Section,
    /// The footer that ends the revision. In a linearized file's first
    /// revision, the one after the main section; it names the first-page
    /// section.
    pub footer: Footer,
    /// The `/XRefStm` stream of a hybrid-reference classic section.
    pub companion: Option<XrefStream>,
    /// `/Prev`: offset of the previous revision's section. None for a
    /// linearized file's first revision, whose first-page `/Prev` names
    /// [`MainSection`] instead.
    pub prev: Option<usize>,
    /// The main section of a linearized file's first revision.
    pub main: Option<Box<MainSection>>,
}

/// The second cross-reference section of a linearized file's first revision
/// (ISO 32000-1 Annex F.3). The first-page section near the start of the
/// file, which the file's footer names, links forward to it with `/Prev`.
/// Together the two sections are the cross-reference table of one revision,
/// and the first-page trailer is its trailer. They are searched in `/Prev`
/// order: the first-page section (with its `/XRefStm` stream) first, so it
/// wins where both list an object, as in a hybrid file whose main table
/// marks objects free that the first-page stream holds in object streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainSection {
    pub section: Section,
    /// The `/XRefStm` stream of a hybrid-reference classic main section.
    pub companion: Option<XrefStream>,
    /// The footer right after the first-page section. Its `startxref`
    /// names 0 or the first-page section.
    pub first_page_footer: Footer,
}

/// Classic entries first; they take precedence over the companion stream.
fn section_entries<'a>(
    section: &'a Section,
    companion: Option<&'a XrefStream>,
) -> impl Iterator<Item = &'a XrefEntry> {
    let (classic, rest): (Option<&XrefSection>, &[XrefEntry]) = match section {
        Section::Classic(section) => (Some(section), companion.map_or(&[][..], |c| &c.entries)),
        Section::Stream(stream) => (None, &stream.entries),
    };
    classic
        .into_iter()
        .flat_map(XrefSection::entries)
        .chain(rest.iter())
}

impl Revision {
    /// Where the section starts: the `xref` keyword or the stream object.
    pub fn section_offset(&self) -> usize {
        match &self.section {
            Section::Classic(section) => section.xref.start,
            Section::Stream(stream) => stream.object.span.start,
        }
    }

    /// The trailer dictionary (the stream dictionary for xref streams).
    pub fn trailer(&self) -> &Dictionary {
        match &self.section {
            Section::Classic(section) => section.trailer.as_dictionary().unwrap_or(&EMPTY),
            Section::Stream(stream) => stream.dictionary(),
        }
    }

    /// Every entry of this revision, in search order: the first entry for an
    /// object is the one in effect. For hybrid files the classic table comes
    /// first and takes precedence over the companion stream. The entries of
    /// a linearized file's main section follow those of the first-page
    /// section (ISO 32000-1 §7.5.8.4 search order, with the main section as
    /// the `/Prev` target).
    pub fn entries(&self) -> impl Iterator<Item = &XrefEntry> {
        let main = self
            .main
            .as_deref()
            .into_iter()
            .flat_map(|main| section_entries(&main.section, main.companion.as_ref()));
        section_entries(&self.section, self.companion.as_ref()).chain(main)
    }

    /// The revision's sections in file order: the section the footer names,
    /// then the main section of a linearized file.
    pub fn sections(&self) -> impl Iterator<Item = &Section> {
        std::iter::once(&self.section).chain(self.main.as_deref().map(|main| &main.section))
    }
}

static EMPTY: Dictionary = Dictionary {
    entries: Vec::new(),
};

fn fail(kind: Kind, offset: usize, detail: &'static str) -> SyntaxError {
    SyntaxError::new(kind, offset, detail)
}

/// The `startxref` that must directly follow an xref stream object.
fn stream_footer(
    input: &[u8],
    stream: &XrefStream,
    ending: Ending,
    limits: StructureLimits,
) -> Result<Footer, SyntaxError> {
    let mut parser = Parser::over_file(input, limits.object);
    parser.seek(stream.object.span.end)?;
    let token = parser.next_token()?.ok_or_else(|| {
        fail(
            Kind::MissingStartxref,
            stream.object.span.end,
            "missing startxref after xref stream",
        )
    })?;
    if !matches!(&token.kind, TokenKind::Keyword(k) if k == b"startxref") {
        return Err(fail(
            Kind::InvalidEof,
            token.span.start,
            "xref stream does not lead to startxref",
        ));
    }
    ending.footer(
        input,
        token.span,
        stream.object.span.start,
        limits.footer_bytes,
        "xref stream does not lead to final startxref",
    )
}

/// `/Prev` of a classic trailer: absent, or a unique non-negative integer.
fn classic_prev(section: &XrefSection) -> Result<Option<u64>, SyntaxError> {
    let has_prev = section
        .trailer
        .as_dictionary()
        .is_some_and(|d| d.iter().any(|e| e.key == b"Prev"));
    match (has_prev, section.prev) {
        (false, _) => Ok(None),
        (true, Some(prev)) => Ok(Some(prev)),
        (true, None) => Err(fail(
            Kind::InvalidTrailer,
            section.trailer.span.start,
            "Prev must be a unique non-negative integer",
        )),
    }
}

/// The first object of the file, when it is a linearization parameter
/// dictionary (ISO 32000-1 Annex F.2): a dictionary with a `/Linearized`
/// key, read like any object, so a broken one is just not one.
fn linearization_dictionary(input: &[u8], limits: StructureLimits) -> Option<IndirectObject> {
    let mut parser = Parser::over_file(input, limits.object);
    parser.seek(8).ok()?;
    let token = parser.next_token().ok()??;
    if !matches!(token.kind, TokenKind::Integer(_)) {
        return None;
    }
    let mut small = limits;
    small.object_bytes = small.object_bytes.min(64 * 1024);
    match parse_indirect_object(input, token.span.start, small) {
        Ok(ObjectParse::Complete(object))
            if object.stream.is_none()
                && object
                    .body
                    .as_dictionary()
                    .is_some_and(|d| d.iter().any(|e| e.key == b"Linearized")) =>
        {
            Some(object)
        }
        _ => None,
    }
}

/// The first byte after `pos` that is neither white space nor in a comment.
fn skip_gap(input: &[u8], mut pos: usize) -> usize {
    loop {
        match input.get(pos) {
            Some(byte) if is_whitespace(*byte) => pos += 1,
            Some(b'%') => {
                while input.get(pos).is_some_and(|b| !matches!(b, b'\r' | b'\n')) {
                    pos += 1;
                }
            }
            _ => return pos,
        }
    }
}

/// One cross-reference section with its footer, as read from the file.
struct Part {
    section: Section,
    footer: Footer,
    companion: Option<XrefStream>,
    prev: Option<usize>,
}

/// Reads the section at `offset` and the footer `ending` asks for.
/// `main` marks the main section of a linearized file, whose trailer may
/// leave `/Root` to the first-page trailer. `entries` counts entries
/// across sections against the limit.
fn read_part(
    input: &[u8],
    offset: usize,
    ending: Ending,
    main: bool,
    limits: StructureLimits,
    entries: &mut usize,
    budget: &mut WorkBudget,
) -> Result<Part, SyntaxError> {
    let mut section_limits = limits;
    section_limits.xref_entries = limits.xref_entries.saturating_sub(*entries);
    let is_stream = input.get(offset).is_some_and(u8::is_ascii_digit);
    let (section, footer, companion, prev) = if is_stream {
        let stream = if main {
            parse_main_xref_stream(input, offset, section_limits, budget)?
        } else {
            parse_xref_stream(input, offset, section_limits, budget)?
        };
        let footer = stream_footer(input, &stream, ending, limits)?;
        let prev = stream.prev;
        *entries += stream.entries.len();
        (Section::Stream(stream), footer, None, prev)
    } else {
        let section = parse_section(input, offset, ending, !main, section_limits)?;
        SyntaxError::charge(budget, section.span.len(), offset)?;
        let prev = classic_prev(&section)?;
        *entries += section.entries().count();
        let companion = match section.xref_stm {
            Some(at) => {
                let at = usize::try_from(at).map_err(|_| {
                    fail(
                        Kind::InvalidTrailer,
                        section.trailer.span.start,
                        "XRefStm offset exceeds platform",
                    )
                })?;
                let mut companion_limits = limits;
                companion_limits.xref_entries = limits.xref_entries.saturating_sub(*entries);
                let companion = parse_companion_xref_stream(input, at, companion_limits, budget)?;
                *entries += companion.entries.len();
                Some(companion)
            }
            None if section
                .trailer
                .as_dictionary()
                .is_some_and(|d| d.iter().any(|e| e.key == b"XRefStm")) =>
            {
                return Err(fail(
                    Kind::InvalidTrailer,
                    section.trailer.span.start,
                    "XRefStm must be a unique non-negative integer",
                ));
            }
            None => None,
        };
        let footer = section.footer;
        (Section::Classic(section), footer, companion, prev)
    };
    if *entries > limits.xref_entries {
        return Err(fail(
            Kind::ResourceLimit,
            offset,
            "cumulative xref entry limit exceeded",
        ));
    }
    let prev = prev
        .map(|prev| {
            usize::try_from(prev).map_err(|_| {
                fail(
                    Kind::InvalidRevisionLink,
                    offset,
                    "Prev offset exceeds input",
                )
            })
        })
        .transpose()?;
    Ok(Part {
        section,
        footer,
        companion,
        prev,
    })
}

/// The first revision of a linearized file (ISO 32000-1 Annex F.3), when
/// the section at `offset` is its first-page section: the first structure
/// after the linearization dictionary, with its own footer, and a `/Prev`
/// that points forward to the main section. The main section has no
/// `/Prev` and is followed by the footer `ending` asks for, which names the
/// first-page section. None when the section at `offset` is not laid out
/// that way; it is then read as an ordinary section.
fn read_linearized(
    input: &[u8],
    offset: usize,
    ending: Ending,
    first_page: Option<usize>,
    limits: StructureLimits,
    entries: &mut usize,
    budget: &mut WorkBudget,
) -> Result<Option<(Part, MainSection)>, SyntaxError> {
    if first_page != Some(offset) {
        return Ok(None);
    }
    let mut counted = *entries;
    let first = match read_part(
        input,
        offset,
        Ending::FirstPage,
        false,
        limits,
        &mut counted,
        budget,
    ) {
        Ok(first) => first,
        Err(error) if error.kind == Kind::BudgetExhausted => return Err(error),
        Err(_) => return Ok(None),
    };
    let Some(main_at) = first.prev.filter(|prev| *prev > offset) else {
        return Ok(None);
    };
    let main = read_part(input, main_at, ending, true, limits, &mut counted, budget)?;
    if main.prev.is_some() {
        return Err(fail(
            Kind::InvalidRevisionLink,
            main_at,
            "main xref section of a linearized file has Prev",
        ));
    }
    *entries = counted;
    Ok(Some((
        Part {
            section: first.section,
            footer: main.footer,
            companion: first.companion,
            prev: None,
        },
        MainSection {
            section: main.section,
            companion: main.companion,
            first_page_footer: first.footer,
        },
    )))
}

/// Parses every revision, oldest first, by following `/Prev` from the
/// final footer.
///
/// `/Prev` must point to an earlier offset, with one exception: in a
/// linearized file the first-page section links forward to the main
/// section, and the two form the first revision (see [`MainSection`]).
pub fn parse_revisions(
    input: &[u8],
    limits: StructureLimits,
    budget: &mut WorkBudget,
) -> Result<Vec<Revision>, SyntaxError> {
    let final_footer = parse_footer(input, limits.footer_bytes)?;
    let first_page = linearization_dictionary(input, limits).map(|o| skip_gap(input, o.span.end));
    let mut newest_first: Vec<(Part, Option<Box<MainSection>>)> = Vec::new();
    let mut offset = final_footer.xref_offset;
    let mut ending = Ending::Final(final_footer);
    let mut entries = 0usize;
    loop {
        if newest_first.len() >= limits.revisions {
            return Err(fail(Kind::ResourceLimit, offset, "revision limit exceeded"));
        }
        let (part, main) = match read_linearized(
            input,
            offset,
            ending,
            first_page,
            limits,
            &mut entries,
            budget,
        )? {
            Some((part, main)) => (part, Some(Box::new(main))),
            None => (
                read_part(input, offset, ending, false, limits, &mut entries, budget)?,
                None,
            ),
        };
        let prev = part.prev;
        newest_first.push((part, main));
        let Some(prev) = prev else { break };
        if prev >= offset {
            return Err(fail(
                Kind::UnsupportedSyntax,
                offset,
                "Prev does not point to an earlier section",
            ));
        }
        offset = prev;
        ending = Ending::Own { xref_offset: prev };
    }

    let count = newest_first.len();
    let mut revisions = Vec::new();
    revisions
        .try_reserve_exact(count)
        .map_err(|_| SyntaxError::allocation(0, "revision allocation failed"))?;
    let mut start = 0usize;
    for (index, (part, main)) in newest_first.into_iter().rev().enumerate() {
        let footer = part.footer;
        let end = if index + 1 == count {
            input.len()
        } else {
            footer.eof.end
        };
        let revision = Revision {
            index,
            span: ByteSpan { start, end },
            section: part.section,
            footer,
            companion: part.companion,
            prev: part.prev,
            main,
        };
        if revision.section_offset() < start || footer.eof.end <= start {
            return Err(fail(
                Kind::InvalidRevisionLink,
                revision.section_offset(),
                "revision section lies inside an earlier revision",
            ));
        }
        start = end;
        revisions.push(revision);
    }
    Ok(revisions)
}

/// What a byte range of the file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RegionKind {
    Header,
    Whitespace,
    Comment,
    /// An indirect object, streams included.
    Object,
    /// A classic `xref` keyword and its subsections.
    XrefTable,
    /// The `trailer` keyword and dictionary.
    Trailer,
    /// `startxref`, the offset and `%%EOF`.
    Footer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub span: ByteSpan,
    pub kind: RegionKind,
    pub revision: usize,
}

/// What an indirect object is, as far as file structure is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ObjectRole {
    Ordinary,
    /// `/Type /XRef`: the revision's own xref stream or a hybrid companion.
    XrefStream,
    /// `/Type /ObjStm`.
    ObjectStream,
}

/// An indirect object located in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalObject {
    pub id: ObjRef,
    /// The revision whose bytes contain the object.
    pub revision: usize,
    pub span: ByteSpan,
    /// The raw stream data, for streams.
    pub stream_data: Option<ByteSpan>,
    pub role: ObjectRole,
}

/// An object stored in an object stream and confirmed there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressedMember {
    pub id: ObjRef,
    /// The revision whose cross-reference entry names it.
    pub revision: usize,
    pub container: ObjRef,
    pub index: u64,
    /// The member in the container's decoded data.
    pub member: CompressedObject,
}

/// The file's complete physical layout. Built only when every byte is
/// accounted for; otherwise [`build_inventory`] fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    pub header: Header,
    /// Oldest first.
    pub revisions: Vec<Revision>,
    /// In file order, covering the input without gaps or overlaps.
    pub regions: Vec<Region>,
    /// In file order.
    pub objects: Vec<PhysicalObject>,
    /// In revision order, then entry order.
    pub compressed: Vec<CompressedMember>,
    /// Present when the file is laid out as linearized: its first revision
    /// has a [`MainSection`].
    pub linearization: Option<Linearization>,
    /// Per revision, its entries by object number (classic before companion).
    index: Vec<BTreeMap<u32, XrefEntry>>,
    /// Retained bytes reserved for `regions`, `objects` and `compressed`.
    retained: Retained,
}

/// The linearization parameter dictionary (ISO 32000-1 Annex F.2), the
/// first object of a linearized file. Only what the file declares; hint
/// tables are not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Linearization {
    /// The dictionary object; the first-page section indexes it.
    pub object: ObjRef,
    pub span: ByteSpan,
    /// `/L`, the declared file length, when a unique non-negative integer.
    /// It differs from the file length when the file was changed after
    /// linearization, usually by an incremental update.
    pub file_length: Option<u64>,
}

impl Inventory {
    /// Retained bytes reserved for the inventory's region, object and
    /// compressed-member lists, held until it is dropped.
    pub fn retained_bytes(&self) -> usize {
        self.retained.0.bytes()
    }

    /// The newest entry for `object` in revision `revision` or earlier: the
    /// cross-reference view as of that revision.
    pub fn entry_as_of(&self, revision: usize, object: u32) -> Option<(usize, &XrefEntry)> {
        lookup(&self.index, revision, object)
    }

    /// The newest entry for `object` in the whole file.
    pub fn entry(&self, object: u32) -> Option<(usize, &XrefEntry)> {
        self.entry_as_of(self.revisions.len().saturating_sub(1), object)
    }

    /// The located object at `offset`, if any.
    pub fn object_at(&self, offset: usize) -> Option<&PhysicalObject> {
        self.objects
            .binary_search_by_key(&offset, |o| o.span.start)
            .ok()
            .and_then(|i| self.objects.get(i))
    }
}

impl Inventory {
    /// Parses the located object `object` again from `input`, resolving an
    /// indirect `/Length` through the cross-reference view of the revision
    /// that contains it, exactly as [`build_inventory`] did.
    ///
    /// `input` must be the bytes the inventory was built from.
    pub fn parse_object(
        &self,
        input: &[u8],
        object: &PhysicalObject,
        limits: StructureLimits,
    ) -> Result<IndirectObject, SyntaxError> {
        let at = object.span.start;
        // The caller charges a re-parse from the inventory's spans.
        let mut length_work = 0;
        let parsed = parse_indirect_object_with_length(input, at, limits, |target| {
            resolve_length(
                input,
                &self.index,
                object.revision,
                target,
                limits,
                &mut length_work,
            )
        })?;
        let ObjectParse::Complete(parsed) = parsed else {
            return Err(fail(
                Kind::UnsupportedSyntax,
                at,
                "indirect stream length could not be resolved",
            ));
        };
        if parsed.id != object.id || parsed.span != object.span {
            return Err(fail(
                Kind::ObjectNumberMismatch,
                at,
                "object differs from the inventoried object at this offset",
            ));
        }
        Ok(parsed)
    }
}

fn lookup(
    index: &[BTreeMap<u32, XrefEntry>],
    revision: usize,
    object: u32,
) -> Option<(usize, &XrefEntry)> {
    index
        .get(..=revision)?
        .iter()
        .enumerate()
        .rev()
        .find_map(|(r, entries)| entries.get(&object).map(|entry| (r, entry)))
}

fn role(object: &IndirectObject) -> ObjectRole {
    let kind = object
        .body
        .as_dictionary()
        .and_then(|d| d.get(b"Type").unique())
        .and_then(Value::as_name);
    match (object.stream.is_some(), kind) {
        (true, Some(b"XRef")) => ObjectRole::XrefStream,
        (true, Some(b"ObjStm")) => ObjectRole::ObjectStream,
        _ => ObjectRole::Ordinary,
    }
}

/// Splits `[start, end)` into white-space and comment regions, failing on
/// anything else. A comment must end at a line break before `end`.
fn gap(
    input: &[u8],
    start: usize,
    end: usize,
    revision: usize,
    regions: &mut Vec<Region>,
    retained: &mut Retaining,
) -> Result<(), SyntaxError> {
    let at = |i: usize| input.get(i).copied().unwrap_or(0);
    let mut pos = start;
    while pos < end {
        let begin = pos;
        let kind = if is_whitespace(at(pos)) {
            while pos < end && is_whitespace(at(pos)) {
                pos += 1;
            }
            RegionKind::Whitespace
        } else if at(pos) == b'%' {
            while pos < end && !matches!(at(pos), b'\r' | b'\n') {
                pos += 1;
            }
            if pos == end && end < input.len() && !matches!(at(end), b'\r' | b'\n') {
                return Err(fail(
                    Kind::UnownedBytes,
                    begin,
                    "comment runs into the next structure",
                ));
            }
            RegionKind::Comment
        } else {
            return Err(fail(
                Kind::UnownedBytes,
                pos,
                "bytes between structures are not white space, a comment or an indexed object",
            ));
        };
        let region = Region {
            span: ByteSpan {
                start: begin,
                end: pos,
            },
            kind,
            revision,
        };
        retained.push(regions, region, begin)?;
    }
    Ok(())
}

/// Reserves retained bytes for the inventory's growing vectors as their
/// capacity grows. White space and comment runs make a region each, so a
/// file of short comment lines needs about 16 bytes of inventory per input
/// byte; that memory is held against the run's `RetainedBytes` limit.
struct Retaining {
    charge: RetainedCharge,
}

impl Retaining {
    fn push<T>(&mut self, items: &mut Vec<T>, item: T, offset: usize) -> Result<(), SyntaxError> {
        if items.len() == items.capacity() {
            let extra = items.capacity().max(16);
            let bytes = extra.saturating_mul(std::mem::size_of::<T>());
            if !self.charge.grow(bytes) {
                return Err(fail(
                    Kind::RetainedBudgetExhausted,
                    offset,
                    "retained-bytes budget cannot hold the file's inventory",
                ));
            }
            items
                .try_reserve_exact(extra)
                .map_err(|_| SyntaxError::allocation(offset, "inventory allocation failed"))?;
        }
        items.push(item);
        Ok(())
    }
}

/// The retained-bytes reservation an [`Inventory`] holds while it lives.
/// Clones share it; it takes no part in comparisons.
#[derive(Debug, Clone)]
struct Retained(Arc<RetainedCharge>);

impl PartialEq for Retained {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Retained {}

/// A structure a revision owns, before gaps are filled in.
struct Owned {
    span: ByteSpan,
    kind: RegionKind,
    object: Option<PhysicalObject>,
}

/// Resolves an indirect `/Length` through the cross-reference view as of
/// `revision`: the target must be an uncompressed object holding an integer.
fn resolve_length(
    input: &[u8],
    index: &[BTreeMap<u32, XrefEntry>],
    revision: usize,
    target: ObjRef,
    limits: StructureLimits,
    work: &mut usize,
) -> Option<(u64, ByteSpan)> {
    let (_, entry) = lookup(index, revision, target.num)?;
    let EntryKind::InUse { offset } = entry.kind else {
        return None;
    };
    if entry.generation != target.generation {
        return None;
    }
    let mut small = limits;
    // A length object is a few bytes; never parse a large object for it.
    small.object_bytes = small.object_bytes.min(4096);
    // At most `small.object_bytes`: charged as read whatever the outcome.
    *work = work.saturating_add(small.object_bytes);
    let ObjectParse::Complete(object) = parse_indirect_object(input, offset, small).ok()? else {
        return None;
    };
    *work = work.saturating_sub(small.object_bytes) + object.parsed_bytes();
    if object.id != target || object.stream.is_some() {
        return None;
    }
    let ValueKind::Integer(number) = &object.body.kind else {
        return None;
    };
    let value = crate::structure::unsigned(number.spelling()).ok()?;
    Some((value, object.body.span))
}

/// Locates and checks every structure of every revision, and confirms every
/// compressed entry against its object stream.
///
/// Rejected rather than guessed: bytes no entry accounts for, overlapping
/// structures, objects outside the revision that indexes them, entries that
/// disagree with the object found at their offset, `/Size` values that do
/// not match the highest object number, and compressed entries whose object
/// stream does not hold that object at that index.
///
/// Charges `budget` the work: bytes of every section, object and gap read,
/// and every stream decoded. Running out is
/// [`SyntaxErrorKind::BudgetExhausted`](crate::SyntaxErrorKind::BudgetExhausted).
pub fn build_inventory(
    input: &[u8],
    limits: StructureLimits,
    budget: &mut WorkBudget,
) -> Result<Inventory, SyntaxError> {
    let header = parse_header(input)?;
    let revisions = parse_revisions(input, limits, budget)?;
    let mut retained = Retaining {
        charge: budget.retain(0).map_err(|_| {
            fail(
                Kind::RetainedBudgetExhausted,
                0,
                "retained-bytes budget cannot hold the file's inventory",
            )
        })?,
    };
    let mut index: Vec<BTreeMap<u32, XrefEntry>> = Vec::new();
    let mut regions = Vec::new();
    let mut objects: Vec<PhysicalObject> = Vec::new();
    let mut compressed = Vec::new();
    let mut containers: HashMap<usize, Vec<CompressedObject>> = HashMap::new();
    let mut located: HashMap<usize, PhysicalObject> = HashMap::new();
    let mut highest = 0u32;

    for revision in &revisions {
        let r = revision.index;
        check_trailer(revision, &mut highest)?;
        let mut entries = BTreeMap::new();
        for entry in revision.entries() {
            // The first entry for an object wins: see `Revision::entries`.
            entries.entry(entry.object).or_insert(*entry);
        }
        index.push(entries);

        let mut owned: Vec<Owned> = Vec::new();
        if r == 0 {
            owned.push(Owned {
                span: header.span,
                kind: RegionKind::Header,
                object: None,
            });
        }
        for section in revision.sections() {
            if let Section::Classic(section) = section {
                owned.push(Owned {
                    span: ByteSpan {
                        start: section.xref.start,
                        end: section.trailer_keyword.start,
                    },
                    kind: RegionKind::XrefTable,
                    object: None,
                });
                owned.push(Owned {
                    span: ByteSpan {
                        start: section.trailer_keyword.start,
                        end: section.trailer.span.end,
                    },
                    kind: RegionKind::Trailer,
                    object: None,
                });
            }
        }
        let first_page_footer = revision.main.as_ref().map(|main| main.first_page_footer);
        for footer in std::iter::once(revision.footer).chain(first_page_footer) {
            owned.push(Owned {
                span: ByteSpan {
                    start: footer.startxref.start,
                    end: footer.eof.end,
                },
                kind: RegionKind::Footer,
                object: None,
            });
        }

        // Objects: every in-use entry of this revision, plus the xref stream
        // and hybrid companion, which may not index themselves.
        let mut targets: BTreeMap<usize, ObjRef> = BTreeMap::new();
        for entry in index[r].values() {
            if let EntryKind::InUse { offset } = entry.kind
                && targets.insert(offset, entry.id()).is_some()
            {
                return Err(fail(
                    Kind::InvalidObjectOffset,
                    offset,
                    "two cross-reference entries point to the same offset",
                ));
            }
        }
        let streams = revision
            .sections()
            .filter_map(|section| match section {
                Section::Stream(stream) => Some(stream),
                Section::Classic(_) => None,
            })
            .chain(revision.companion.as_ref())
            .chain(
                revision
                    .main
                    .as_ref()
                    .and_then(|main| main.companion.as_ref()),
            );
        for stream in streams {
            let at = stream.object.span.start;
            match targets.get(&at) {
                Some(id) if *id == stream.object.id => {}
                Some(_) => {
                    return Err(fail(
                        Kind::ObjectNumberMismatch,
                        at,
                        "entry at the xref stream's offset names another object",
                    ));
                }
                None => {
                    targets.insert(at, stream.object.id);
                }
            }
        }
        let mut previous_end = revision.span.start;
        for (&offset, &id) in &targets {
            if offset < revision.span.start || offset >= revision.span.end {
                return Err(fail(
                    Kind::UnsupportedSyntax,
                    offset,
                    "entry points outside the revision that indexes it",
                ));
            }
            if offset < previous_end {
                return Err(fail(
                    Kind::OverlappingStructure,
                    offset,
                    "object starts inside another object",
                ));
            }
            let mut length_work = 0;
            let parsed = parse_indirect_object_with_length(input, offset, limits, |target| {
                resolve_length(input, &index, r, target, limits, &mut length_work)
            })?;
            SyntaxError::charge(budget, length_work, offset)?;
            let object = match parsed {
                ObjectParse::Complete(object) => object,
                ObjectParse::NeedsLength { length_span, .. } => {
                    return Err(fail(
                        Kind::UnsupportedSyntax,
                        length_span.start,
                        "indirect stream length could not be resolved",
                    ));
                }
            };
            if object.id.num != id.num {
                return Err(fail(
                    Kind::ObjectNumberMismatch,
                    offset,
                    "object number differs from xref entry",
                ));
            }
            if object.id.generation != id.generation {
                return Err(fail(
                    Kind::GenerationMismatch,
                    offset,
                    "generation differs from xref entry",
                ));
            }
            SyntaxError::charge(budget, object.parsed_bytes(), offset)?;
            previous_end = object.span.end;
            owned.push(Owned {
                span: object.span,
                kind: RegionKind::Object,
                object: Some(PhysicalObject {
                    id,
                    revision: r,
                    span: object.span,
                    stream_data: object.stream.as_ref().map(|s| s.data),
                    role: role(&object),
                }),
            });
        }

        // Physical coverage of the revision.
        owned.sort_by_key(|o| o.span.start);
        let mut cursor = revision.span.start;
        for item in owned {
            if item.span.start < cursor {
                return Err(fail(
                    Kind::OverlappingStructure,
                    item.span.start,
                    "structure overlaps another structure",
                ));
            }
            if item.span.end > revision.span.end {
                return Err(fail(
                    Kind::OverlappingStructure,
                    item.span.start,
                    "structure extends past its revision",
                ));
            }
            SyntaxError::charge(budget, item.span.start - cursor, cursor)?;
            gap(
                input,
                cursor,
                item.span.start,
                r,
                &mut regions,
                &mut retained,
            )?;
            let region = Region {
                span: item.span,
                kind: item.kind,
                revision: r,
            };
            retained.push(&mut regions, region, item.span.start)?;
            cursor = item.span.end;
            if let Some(object) = item.object {
                located.insert(object.span.start, object);
                retained.push(&mut objects, object, object.span.start)?;
            }
        }
        SyntaxError::charge(budget, revision.span.end.saturating_sub(cursor), cursor)?;
        gap(
            input,
            cursor,
            revision.span.end,
            r,
            &mut regions,
            &mut retained,
        )?;

        // Compressed entries: the container must be an object stream known
        // as of this revision, holding this object at this index.
        for entry in index[r].values() {
            let EntryKind::Compressed {
                stream,
                index: member_index,
            } = entry.kind
            else {
                continue;
            };
            let container_offset = match lookup(&index, r, stream) {
                Some((
                    _,
                    XrefEntry {
                        kind: EntryKind::InUse { offset },
                        ..
                    },
                )) => *offset,
                _ => {
                    return Err(fail(
                        Kind::InvalidXrefEntry,
                        entry.span.start,
                        "compressed entry names a container that is not an in-use object",
                    ));
                }
            };
            let container = located.get(&container_offset).copied().ok_or_else(|| {
                fail(
                    Kind::InvalidXrefEntry,
                    entry.span.start,
                    "compressed entry's container was not located",
                )
            })?;
            if container.role != ObjectRole::ObjectStream {
                return Err(fail(
                    Kind::InvalidXrefEntry,
                    entry.span.start,
                    "compressed entry's container is not an object stream",
                ));
            }
            if let std::collections::hash_map::Entry::Vacant(slot) =
                containers.entry(container_offset)
            {
                let mut length_work = 0;
                let parsed =
                    parse_indirect_object_with_length(input, container_offset, limits, |target| {
                        let revision = container.revision;
                        resolve_length(input, &index, revision, target, limits, &mut length_work)
                    })?;
                SyntaxError::charge(budget, length_work, container_offset)?;
                let ObjectParse::Complete(object) = parsed else {
                    return Err(fail(
                        Kind::UnsupportedSyntax,
                        container_offset,
                        "indirect stream length could not be resolved",
                    ));
                };
                SyntaxError::charge(budget, object.parsed_bytes(), container_offset)?;
                let members = parse_object_stream(input, &object, limits, budget)?.members;
                slot.insert(members);
            }
            let member = containers
                .get(&container_offset)
                .and_then(|members| {
                    usize::try_from(member_index)
                        .ok()
                        .and_then(|i| members.get(i))
                })
                .copied()
                .filter(|member| member.number == entry.object)
                .ok_or_else(|| {
                    fail(
                        Kind::InvalidXrefEntry,
                        entry.span.start,
                        "object stream does not hold this object at this index",
                    )
                })?;
            let at = entry.span.start;
            retained.push(
                &mut compressed,
                CompressedMember {
                    id: entry.id(),
                    revision: r,
                    container: container.id,
                    index: member_index,
                    member,
                },
                at,
            )?;
        }
    }

    let zero_is_free = index
        .first()
        .and_then(|first| first.get(&0))
        .is_some_and(|entry| {
            matches!(entry.kind, EntryKind::Free { .. }) && entry.generation == u16::MAX
        });
    if !zero_is_free {
        return Err(fail(
            Kind::InvalidFreeEntry,
            revisions.first().map_or(0, Revision::section_offset),
            "first revision must list object 0 as free with generation 65535",
        ));
    }
    objects.sort_by_key(|o| o.span.start);
    let linearization = revisions
        .first()
        .filter(|first| first.main.is_some())
        .and_then(|_| linearization_dictionary(input, limits))
        .map(|object| Linearization {
            object: object.id,
            span: object.span,
            file_length: object
                .body
                .as_dictionary()
                .and_then(|d| d.get(b"L").unique())
                .and_then(Value::as_integer)
                .and_then(|length| u64::try_from(length).ok()),
        });
    Ok(Inventory {
        header,
        revisions,
        regions,
        objects,
        compressed,
        linearization,
        index,
        retained: Retained(Arc::new(retained.charge)),
    })
}

/// Trailer facts that make a revision unusable: classic-section problems,
/// a missing `/Root`, and a `/Size` that disagrees with the highest object
/// number defined so far.
fn check_trailer(revision: &Revision, highest: &mut u32) -> Result<(), SyntaxError> {
    for section in revision.sections() {
        if let Section::Classic(section) = section
            && let Some(first) = section.diagnostics.first()
        {
            return Err(first.clone());
        }
    }
    let trailer = revision.trailer();
    let at = revision.section_offset();
    if trailer
        .get(b"Root")
        .unique()
        .and_then(Value::as_reference)
        .is_none()
    {
        return Err(fail(
            Kind::InvalidRoot,
            at,
            "revision trailer has no indirect Root",
        ));
    }
    for entry in revision.entries() {
        *highest = (*highest).max(entry.object);
    }
    // An xref stream is an object of its section even when its own
    // entries leave it out.
    for section in revision.sections() {
        if let Section::Stream(stream) = section {
            *highest = (*highest).max(stream.object.id.num);
        }
    }
    let size = trailer
        .get(b"Size")
        .unique()
        .and_then(Value::as_integer)
        .and_then(|size| u64::try_from(size).ok());
    if size != Some(u64::from(*highest) + 1) {
        return Err(fail(
            Kind::InvalidSize,
            at,
            "Size is not one more than the highest object number so far",
        ));
    }
    Ok(())
}
