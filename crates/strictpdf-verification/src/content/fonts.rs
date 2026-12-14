//! Font dictionaries (ISO 32000-1 §9.6, §9.7, §9.8): every font of a
//! reachable resource dictionary, and the descendant CIDFont of each
//! Type 0 font, with the entries PDF/A reads from the dictionary and its
//! font descriptor.
//!
//! veraPDF reaches fonts through the `Tf` operators that select them; here
//! every font in a reachable resource dictionary counts, used or not
//! (TN0010 A011 treats resources as in use). The embedded program each
//! font kind reads is read too (`super::{sfnt, type1, cff}`).

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use strictpdf_core::{ByteSpan, IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{Decoded, Deref, Document, Field, ResolvedObject, ValueRef};
use strictpdf_parser::{Dictionary, Value, ValueKind};

use super::discovery::FoundResource;
use crate::{NameEntry, Observation};

/// How a font dictionary was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FontRole {
    /// An entry of a `/Font` resource dictionary.
    Resource,
    /// The first entry of a Type 0 font's `/DescendantFonts`.
    Descendant,
}

/// Which font descriptor key holds the embedded font program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FontFileKey {
    FontFile,
    FontFile2,
    FontFile3,
}

/// The embedded font program stream (§9.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFileFact {
    pub key: FontFileKey,
    pub object: ObjRef,
    /// The stream's `/Subtype`.
    pub subtype: NameEntry,
}

/// The embedded program a font's kind reads, as far as it was read. Which
/// stream that is follows veraPDF: `/FontFile`, else a Type1C or OpenType
/// `/FontFile3`, for Type 1 fonts; `/FontFile2`, else `/FontFile3`, for
/// TrueType fonts; `/FontFile2`, else a CIDFontType0C or OpenType
/// `/FontFile3`, for CIDFontType2 fonts; a CIDFontType0C or OpenType
/// `/FontFile3` for CIDFontType0 fonts.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FontProgram {
    /// No program the font's kind reads (Type 0 and Type 3 fonts never
    /// have one).
    None,
    /// A TrueType program (or OpenType with TrueType rules).
    TrueType(SfntFacts),
    /// A Type 1 program.
    Type1(Type1Facts),
    /// A CFF program, bare or in an OpenType `CFF ` table.
    Cff(CffFacts),
    /// The program does not read as its kind.
    Malformed(&'static str),
    /// The stream data cannot be decoded.
    Undecodable,
    /// The data was not read (an unsupported filter, a gap); the font
    /// facts are incomplete.
    Unread,
}

impl FontProgram {
    /// Whether a program was read and is well formed (veraPDF's
    /// `containsFontFile`), when that is known.
    pub fn parsed(&self) -> Option<bool> {
        match self {
            Self::TrueType(_) | Self::Type1(_) | Self::Cff(_) => Some(true),
            Self::None | Self::Malformed(_) | Self::Undecodable => Some(false),
            _ => None,
        }
    }
}

/// What a TrueType or OpenType program holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SfntFacts {
    /// CFF outlines (`OTTO`, or a `CFF ` table).
    pub cff: bool,
    /// The (platform, encoding) of each `cmap` encoding record.
    pub cmaps: Vec<(u16, u16)>,
    /// `maxp` numGlyphs.
    pub num_glyphs: Option<u16>,
    /// `hhea` numberOfHMetrics: the glyphs with their own width.
    pub h_metrics: u16,
    /// `head` unitsPerEm; 2048 without a `head` table, as veraPDF assumes.
    pub units_per_em: u16,
    /// The `hmtx` advance widths, by GID (as many as the table holds, up
    /// to numberOfHMetrics).
    pub advances: Vec<u16>,
    /// The `cmap` subtables, in record order.
    pub subtables: Vec<CmapSubtable>,
    /// The glyph names of a `post` table in format 2 or 2.5, with their
    /// GIDs (the last GID for a repeated name); `None` without such a table.
    pub post_names: Option<BTreeMap<Vec<u8>, u16>>,
}

/// A `cmap` subtable as veraPDF reads it: formats 0, 4 and 6 map codes to
/// GIDs; other formats map nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmapSubtable {
    pub platform: u16,
    pub encoding: u16,
    /// GIDs by character code.
    pub mapping: BTreeMap<u32, u16>,
    /// The first code the subtable maps (veraPDF's sample code).
    pub sample: Option<u32>,
}

impl SfntFacts {
    pub fn has_cmap(&self, platform: u16, encoding: u16) -> bool {
        self.cmaps.contains(&(platform, encoding))
    }

    /// The first subtable for (platform, encoding).
    pub fn subtable(&self, platform: u16, encoding: u16) -> Option<&CmapSubtable> {
        self.subtables
            .iter()
            .find(|s| s.platform == platform && s.encoding == encoding)
    }

    /// The glyph count veraPDF uses: `maxp` numGlyphs, else the number of
    /// horizontal metrics.
    pub fn glyph_count(&self) -> u16 {
        self.num_glyphs.unwrap_or(self.h_metrics)
    }
}

/// What a Type 1 program holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Type1Facts {
    /// The names of the charstrings that set a width, in program order
    /// (veraPDF's charset of the program).
    pub glyphs: Vec<Vec<u8>>,
    /// The advance width of each of those glyphs, truncated to an integer
    /// and scaled to 1000 units per em by a FontMatrix other than the
    /// default, as veraPDF keeps them.
    pub widths: BTreeMap<Vec<u8>, i64>,
    /// The program's built-in encoding: glyph names by code, "" for an
    /// entry that is not a name, nothing for a code the encoding does not
    /// reach (or without `/Encoding`).
    pub encoding: BTreeMap<u8, Vec<u8>>,
}

/// What a CFF program holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CffFacts {
    /// The number of charstrings.
    pub glyphs: u32,
    pub charset: CffCharset,
    /// The encoding of a name-keyed font; `None` for a CID-keyed one.
    pub encoding: Option<CffEncoding>,
    /// The advance widths by GID, per 1000 em, as veraPDF computes them
    /// from Type 2 charstrings; `None` for a CID-keyed font and for other
    /// charstring types.
    pub widths: Option<Vec<Width>>,
}

/// The encoding of a name-keyed CFF font.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CffEncoding {
    /// The predefined Standard encoding.
    Standard,
    /// The predefined Expert encoding.
    Expert,
    /// GIDs by code (256 of them; 0 for a code the encoding leaves out),
    /// supplements applied.
    Custom(Vec<u16>),
}

/// A CFF charset.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CffCharset {
    /// A name-keyed font: glyph names by GID, `.notdef` first.
    Names(Vec<Vec<u8>>),
    /// A CID-keyed font: (CID, GID) pairs by CID, CID 0 first.
    Cids(Vec<(u32, u32)>),
}

/// A font descriptor's `/CIDSet` (§9.8.3).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CidSet {
    /// Absent, or not a stream.
    Absent,
    /// The first 16384 decoded bytes, as veraPDF reads them.
    Bytes(Vec<u8>),
    /// The stream data cannot be decoded.
    Undecodable,
    /// The data was not read; the font facts are incomplete.
    Unread,
}

/// Entries of a font descriptor (§9.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontDescriptorFact {
    /// `/Flags`, when a number (a real is truncated, as veraPDF reads it).
    pub flags: Option<i64>,
    /// The first of `/FontFile`, `/FontFile2` and `/FontFile3` that is a
    /// stream.
    pub font_file: Option<FontFileFact>,
    /// The program the font's kind reads.
    pub program: FontProgram,
    /// The glyph names of `/CharSet`, when a string.
    pub char_set: Option<Vec<Vec<u8>>>,
    /// `/CIDSet`, read for CIDFonts.
    pub cid_set: CidSet,
    /// `/MissingWidth`, when a number.
    pub missing_width: Option<Width>,
}

impl FontDescriptorFact {
    /// The Symbolic flag (bit 3).
    pub fn symbolic(&self) -> bool {
        self.flags.is_some_and(|flags| flags & 4 != 0)
    }
}

/// A font's `/Encoding` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FontEncoding {
    /// Absent or null.
    Absent,
    /// A name: a predefined encoding, or a predefined CMap for Type 0.
    Name(Vec<u8>),
    /// An encoding dictionary (§9.6.6.1).
    Dictionary {
        base_encoding: NameEntry,
        differences: Differences,
    },
    /// An embedded CMap stream (Type 0, §9.7.5.3).
    Stream {
        object: ObjRef,
        cmap_name: NameEntry,
        /// The CMap's `/CIDSystemInfo`.
        cid_system_info: Option<CidSystemInfo>,
        /// The stream dictionary's `/WMode`, when a number.
        dict_wmode: Option<i64>,
        /// The stream dictionary's `/UseCMap`.
        use_cmap: ReferencedCMap,
        /// What the CMap program says.
        program: CMapProgram,
    },
    /// Any other value.
    Malformed,
}

/// An encoding dictionary's `/Differences` entry (§9.6.6.1).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Differences {
    /// The key is not in the dictionary.
    Absent,
    /// An array: its items, through references.
    Array(Vec<DifferencesItem>),
    /// The key is there with another value (null included, as veraPDF's
    /// `knownKey` counts it).
    Other,
}

impl Differences {
    /// Whether the dictionary has the key (veraPDF's `containsDifferences`).
    pub fn present(&self) -> bool {
        !matches!(self, Self::Absent)
    }

    /// The glyph names of the array, in order.
    pub fn names(&self) -> impl Iterator<Item = &[u8]> {
        let items = match self {
            Self::Array(items) => items.as_slice(),
            _ => &[],
        };
        items.iter().filter_map(|item| match item {
            DifferencesItem::Name(name) => Some(name.as_slice()),
            _ => None,
        })
    }
}

/// An item of a `/Differences` array.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DifferencesItem {
    /// An integer: the code of the next name (veraPDF ignores reals).
    Code(i64),
    /// A glyph name.
    Name(Vec<u8>),
    /// Anything else.
    Other,
}

/// A CMap named by `/UseCMap` (§9.7.5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReferencedCMap {
    /// Absent or null.
    Absent,
    Name(Vec<u8>),
    /// An embedded CMap stream, with its `/CMapName`.
    Stream {
        object: ObjRef,
        cmap_name: NameEntry,
    },
    Malformed,
}

/// An embedded CMap's program (PostScript, Adobe TN 5014), as far as
/// PDF/A reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CMapProgram {
    Read {
        /// The value of the last `/WMode <integer> def`.
        wmode: Option<i64>,
        /// The name operands of `usecmap`, in order.
        usecmap: Vec<Vec<u8>>,
        /// The largest CID the program's own `cidrange` and `cidchar`
        /// mappings give (0 without any), as veraPDF's `getMaxCID`.
        max_cid: i64,
    },
    /// The stream data could not be decoded.
    Invalid,
    /// The data was not read (an unsupported filter, a gap); the font
    /// facts are incomplete.
    Unread,
}

/// An integer or real as a width.
fn number_value(kind: &ValueKind) -> Option<Width> {
    match kind {
        ValueKind::Integer(n) | ValueKind::Real(n) => n.as_f64().map(Width),
        _ => None,
    }
}

/// The width a Type 3 glyph procedure sets, as veraPDF's
/// `Type3CharProcParser` reads it: `wx wy d0`, or `wx wy llx lly urx ury
/// d1`, with `wx` a number.
fn type3_width(data: &[u8]) -> Option<Width> {
    use strictpdf_parser::lexer::{Lexer, LexerLimits, TokenKind};
    let mut lexer = Lexer::new(data, LexerLimits::default());
    let mut tokens = Vec::with_capacity(7);
    while tokens.len() < 7 {
        match lexer.next() {
            Ok(Some(token)) => tokens.push(token.kind),
            _ => break,
        }
    }
    let keyword =
        |i: usize, word: &[u8]| matches!(tokens.get(i), Some(TokenKind::Keyword(k)) if k == word);
    if !keyword(2, b"d0") && !keyword(6, b"d1") {
        return None;
    }
    match tokens.first() {
        Some(TokenKind::Integer(n) | TokenKind::Real(n)) => std::str::from_utf8(n)
            .ok()
            .and_then(|t| t.parse::<f64>().ok())
            .map(Width),
        _ => None,
    }
}

/// Reads `/WMode n def`, `/Name usecmap` and the CIDs of `cidrange` and
/// `cidchar` lists from a CMap program. Tokens the PDF lexer cannot read
/// end the scan.
pub(crate) fn read_cmap_program(data: &[u8]) -> CMapProgram {
    use strictpdf_parser::lexer::{Lexer, LexerLimits, TokenKind};
    /// The CID list being read, and the operands of its current entry.
    #[derive(PartialEq)]
    enum List {
        None,
        Range,
        Char,
    }
    let code = |bytes: &[u8]| {
        bytes
            .iter()
            .take(8)
            .fold(0i64, |n, &b| (n << 8) | i64::from(b))
    };
    let mut lexer = Lexer::new(data, LexerLimits::default());
    let mut wmode = None;
    let mut usecmap = Vec::new();
    let mut max_cid = 0i64;
    let mut list = List::None;
    let mut entry: Vec<TokenKind> = Vec::new();
    let mut last: [Option<TokenKind>; 2] = [None, None];
    while let Ok(Some(token)) = lexer.next() {
        match &token.kind {
            TokenKind::Keyword(k) if k == b"def" => {
                if let [Some(TokenKind::Name(name)), Some(TokenKind::Integer(n))] = &last
                    && name == b"WMode"
                {
                    wmode = std::str::from_utf8(n).ok().and_then(|n| n.parse().ok());
                }
            }
            TokenKind::Keyword(k) if k == b"usecmap" => {
                if let Some(TokenKind::Name(name)) = &last[1] {
                    usecmap.push(name.clone());
                }
            }
            TokenKind::Keyword(k) if k == b"begincidrange" => list = List::Range,
            TokenKind::Keyword(k) if k == b"begincidchar" => list = List::Char,
            TokenKind::Keyword(k) if k == b"endcidrange" || k == b"endcidchar" => {
                list = List::None;
                entry.clear();
            }
            kind if list != List::None => {
                entry.push(kind.clone());
                let integer = |kind: &TokenKind| match kind {
                    TokenKind::Integer(n) => std::str::from_utf8(n).ok()?.parse::<i64>().ok(),
                    _ => None,
                };
                let hex = |kind: &TokenKind| match kind {
                    TokenKind::String { bytes, .. } => Some(code(bytes)),
                    _ => None,
                };
                let cid = match (&list, entry.as_slice()) {
                    (List::Range, [start, end, cid]) => {
                        match (hex(start), hex(end), integer(cid)) {
                            (Some(start), Some(end), Some(cid)) => {
                                Some(cid.saturating_add(end.saturating_sub(start)))
                            }
                            _ => None,
                        }
                    }
                    (List::Char, [code, cid]) => hex(code).and(integer(cid)),
                    _ => None,
                };
                let full = matches!((&list, entry.len()), (List::Range, 3) | (List::Char, 2));
                if full {
                    if let Some(cid) = cid {
                        max_cid = max_cid.max(cid);
                    }
                    entry.clear();
                }
            }
            _ => {}
        }
        last = [last[1].take(), Some(token.kind)];
    }
    CMapProgram::Read {
        wmode,
        usecmap,
        max_cid,
    }
}

/// Which font dictionary: the object, or for a direct dictionary the
/// object that holds it and its span there.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FontKey {
    Object(ObjRef),
    Direct { container: ObjRef, span: ByteSpan },
}

/// One font dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFact {
    /// The dictionary object; `None` for a direct dictionary.
    pub object: Option<ObjRef>,
    /// The dictionary, as [`crate::TextShowFact`] names it.
    pub key: FontKey,
    /// A Type 0 font's descendant CIDFont, when a dictionary.
    pub descendant: Option<FontKey>,
    pub role: FontRole,
    /// `/Type`.
    pub type_entry: NameEntry,
    pub subtype: NameEntry,
    pub base_font: NameEntry,
    /// `/FirstChar` and `/LastChar`, when numbers (reals truncated).
    pub first_char: Option<i64>,
    pub last_char: Option<i64>,
    /// `/Widths`, when an array: each item through references, when a
    /// number.
    pub widths: Option<Vec<Option<Width>>>,
    pub encoding: FontEncoding,
    /// `/FontDescriptor`, when a dictionary.
    pub descriptor: Option<FontDescriptorFact>,
    /// `/CIDSystemInfo`, when a dictionary; for a Type 0 font, its
    /// descendant's.
    pub cid_system_info: Option<CidSystemInfo>,
    /// `/CIDToGIDMap` (CIDFonts, §9.7.4).
    pub cid_to_gid_map: CidToGidMap,
    /// A Type 3 font's `/CharProcs`, when a dictionary.
    pub char_procs: Option<BTreeMap<Vec<u8>, CharProc>>,
}

/// A number of a font (a width), compared by its bits.
#[derive(Debug, Clone, Copy)]
pub struct Width(pub f64);

impl PartialEq for Width {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Width {}

/// A Type 3 glyph procedure.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CharProc {
    /// A stream: the width its `d0` or `d1` sets, when the stream starts
    /// as veraPDF's `Type3CharProcParser` expects.
    Stream { width: Option<Width> },
    /// Another non-null value.
    Other,
    /// The stream data was not read (an unsupported filter, a gap).
    Unread,
}

/// A CIDFont's `/CIDToGIDMap` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CidToGidMap {
    /// Absent or null.
    Absent,
    /// The name `Identity`.
    Identity,
    /// A stream: its GIDs by CID (two bytes each, a last odd byte as the
    /// high byte).
    Stream(Vec<u16>),
    /// A stream whose data cannot be decoded.
    Undecodable,
    /// A stream that was not read; the font facts are incomplete.
    Unread,
    /// Any other value.
    Malformed,
}

/// A CIDSystemInfo dictionary (§9.7.3). Registry and Ordering are read
/// from strings or names, as veraPDF does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CidSystemInfo {
    pub registry: Option<Vec<u8>>,
    pub ordering: Option<Vec<u8>>,
    /// `/Supplement`, when a number.
    pub supplement: Option<i64>,
}

/// The bytes of a `/CIDSet` veraPDF reads.
const CID_SET_LIMIT: usize = 16384;

/// The outcome of decoding a stream and reading its data.
enum StreamRead<T> {
    Read(T),
    Invalid,
    Unread,
}

/// The program readers.
#[derive(Debug, Clone, Copy)]
enum Reader {
    Sfnt,
    Type1,
    Cff,
    /// CFF in an OpenType `CFF ` table.
    OpenTypeCff,
}

/// The names of a `/CharSet` string, read with the PDF lexer as veraPDF
/// does; other tokens are skipped and a token it cannot read ends them.
fn glyph_names(data: &[u8]) -> Vec<Vec<u8>> {
    use strictpdf_parser::lexer::{Lexer, LexerLimits, TokenKind};
    let mut lexer = Lexer::new(data, LexerLimits::default());
    let mut names = Vec::new();
    while let Ok(Some(token)) = lexer.next() {
        if let TokenKind::Name(name) = token.kind {
            names.push(name);
        }
    }
    names
}

#[derive(Debug, Default)]
pub(super) struct FontsOutput {
    pub fonts: Vec<Observation<FontFact>>,
    pub gap: Option<IncompleteReason>,
}

impl FontsOutput {
    fn note(&mut self, reason: IncompleteReason) -> Result<(), IncompleteReason> {
        if matches!(reason, IncompleteReason::BudgetExhausted { .. }) {
            return Err(reason);
        }
        self.gap.get_or_insert(reason);
        Ok(())
    }

    /// A key's value through references; `None` absent, null or a gap.
    fn field<'v>(
        &mut self,
        document: &'v Document<'_>,
        dictionary: &'v Dictionary,
        key: &[u8],
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<Option<ValueRef<'v>>, IncompleteReason> {
        match document.field(dictionary, key, budget) {
            Field::Present(_, Deref::Value(value)) => Ok(Some(value)),
            Field::Absent | Field::Present(_, Deref::Null(_)) => Ok(None),
            Field::Duplicate(..) => {
                self.note(IncompleteReason::Malformed {
                    at,
                    detail: "dictionary key given twice",
                })?;
                Ok(None)
            }
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                self.note(reason)?;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn kind(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        key: &[u8],
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<Option<ValueKind>, IncompleteReason> {
        Ok(self
            .field(document, dictionary, key, at, budget)?
            .map(|v| v.value().kind.clone()))
    }

    fn name(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        key: &[u8],
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<NameEntry, IncompleteReason> {
        Ok(match self.kind(document, dictionary, key, at, budget)? {
            None => NameEntry::Absent,
            Some(ValueKind::Name(name)) => NameEntry::Name(name),
            Some(_) => NameEntry::Malformed,
        })
    }

    fn number(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        key: &[u8],
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<Option<i64>, IncompleteReason> {
        Ok(match self.kind(document, dictionary, key, at, budget)? {
            Some(ValueKind::Integer(n)) => n.as_i64(),
            #[allow(clippy::cast_possible_truncation)]
            Some(ValueKind::Real(n)) => n.as_f64().map(|r| r as i64),
            _ => None,
        })
    }

    /// Facts of every found font, and of Type 0 descendants.
    pub fn collect(
        &mut self,
        document: &Document<'_>,
        found: &[FoundResource],
        budget: &mut WorkBudget,
    ) -> Result<(), IncompleteReason> {
        let mut descendants: HashSet<ObjRef> = HashSet::new();
        for resource in found {
            if let FoundResource::Font {
                dictionary,
                object,
                origin,
                span,
            } = resource
            {
                let at = match object {
                    Some(_) => origin.provenance(),
                    None => origin.provenance_of(*span),
                };
                let key = match object {
                    Some(id) => FontKey::Object(*id),
                    None => FontKey::Direct {
                        container: origin.id,
                        span: *span,
                    },
                };
                let fact = self.font(
                    document,
                    dictionary,
                    key.clone(),
                    FontRole::Resource,
                    at,
                    budget,
                )?;
                let mut fact = fact;
                let descendant = if fact.subtype.is(b"Type0") {
                    self.descendant(document, dictionary, &key, at, budget)?
                } else {
                    None
                };
                if let Some((d, _)) = &descendant {
                    fact.cid_system_info.clone_from(&d.cid_system_info);
                    fact.descendant = Some(d.key.clone());
                }
                self.fonts.push(Observation {
                    fact,
                    provenance: at,
                });
                if let Some((d, d_at)) = descendant
                    && d.object.is_none_or(|id| descendants.insert(id))
                {
                    self.fonts.push(Observation {
                        fact: d,
                        provenance: d_at,
                    });
                }
            }
        }
        Ok(())
    }

    /// The first descendant font of a Type 0 font, if it is a dictionary.
    fn descendant(
        &mut self,
        document: &Document<'_>,
        font: &Dictionary,
        parent: &FontKey,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<Option<(FontFact, Provenance)>, IncompleteReason> {
        let Some(array) = self.field(document, font, b"DescendantFonts", at, budget)? else {
            return Ok(None);
        };
        let Some(first) = array.value().as_array().and_then(|a| a.first()) else {
            return Ok(None);
        };
        let first = first.clone();
        let (value, object): (Value, Option<Arc<ResolvedObject>>) =
            match document.deref(&first, budget) {
                Deref::Value(value) => (value.value().clone(), value.object().cloned()),
                Deref::Incomplete(reason) => {
                    self.note(reason)?;
                    return Ok(None);
                }
                _ => return Ok(None),
            };
        let Some(dictionary) = value.as_dictionary() else {
            return Ok(None);
        };
        let key = match &object {
            Some(o) => FontKey::Object(o.origin.id),
            None => {
                let container = match parent {
                    FontKey::Object(id) | FontKey::Direct { container: id, .. } => *id,
                };
                FontKey::Direct {
                    container,
                    span: value.span,
                }
            }
        };
        let at = object.as_ref().map_or(at, |o| o.origin.provenance());
        let fact = self.font(document, dictionary, key, FontRole::Descendant, at, budget)?;
        Ok(Some((fact, at)))
    }

    /// A `/CIDSystemInfo` entry: a dictionary, or (for CMaps, as PDF 1.4
    /// allowed) an array whose first item is one.
    fn system_info(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        allow_array: bool,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<Option<CidSystemInfo>, IncompleteReason> {
        let Some(value) = self.field(document, dictionary, b"CIDSystemInfo", at, budget)? else {
            return Ok(None);
        };
        let info = match &value.value().kind {
            ValueKind::Dictionary(d) => d.clone(),
            ValueKind::Array(items) if allow_array => {
                let Some(first) = items.first() else {
                    return Ok(None);
                };
                match document.deref(first, budget) {
                    Deref::Value(v) => match v.value().as_dictionary() {
                        Some(d) => d.clone(),
                        None => return Ok(None),
                    },
                    Deref::Incomplete(reason) => {
                        self.note(reason)?;
                        return Ok(None);
                    }
                    _ => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        let text = |key: &[u8], this: &mut Self, budget: &mut WorkBudget| {
            Ok::<_, IncompleteReason>(match this.kind(document, &info, key, at, budget)? {
                Some(ValueKind::String(s)) => Some(s.bytes),
                Some(ValueKind::Name(n)) => Some(n),
                _ => None,
            })
        };
        let registry = text(b"Registry", self, budget)?;
        let ordering = text(b"Ordering", self, budget)?;
        let supplement = self.number(document, &info, b"Supplement", at, budget)?;
        Ok(Some(CidSystemInfo {
            registry,
            ordering,
            supplement,
        }))
    }

    fn font(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        key: FontKey,
        role: FontRole,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<FontFact, IncompleteReason> {
        let widths = match self.kind(document, dictionary, b"Widths", at, budget)? {
            Some(ValueKind::Array(items)) => Some(
                items
                    .iter()
                    .map(|item| match document.deref(item, budget) {
                        Deref::Value(v) => number_value(&v.value().kind),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        };
        let encoding = self.encoding(document, dictionary, at, budget)?;
        let subtype = self.name(document, dictionary, b"Subtype", at, budget)?;
        let descriptor = self.descriptor(document, dictionary, &subtype, at, budget)?;
        let subtype_is_type3 = subtype.is(b"Type3");
        Ok(FontFact {
            object: match key {
                FontKey::Object(id) => Some(id),
                FontKey::Direct { .. } => None,
            },
            key,
            descendant: None,
            role,
            type_entry: self.name(document, dictionary, b"Type", at, budget)?,
            subtype,
            base_font: self.name(document, dictionary, b"BaseFont", at, budget)?,
            first_char: self.number(document, dictionary, b"FirstChar", at, budget)?,
            last_char: self.number(document, dictionary, b"LastChar", at, budget)?,
            widths,
            encoding,
            descriptor,
            cid_system_info: self.system_info(document, dictionary, false, at, budget)?,
            cid_to_gid_map: self.cid_to_gid_map(document, dictionary, at, budget)?,
            char_procs: if subtype_is_type3 {
                self.char_procs(document, dictionary, at, budget)?
            } else {
                None
            },
        })
    }

    /// A Type 3 font's glyph procedures with the widths they set. A stream
    /// that cannot be decoded has no width; one not read leaves the glyph
    /// facts, not the font facts, incomplete.
    fn char_procs(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<Option<BTreeMap<Vec<u8>, CharProc>>, IncompleteReason> {
        let Some(value) = self.field(document, dictionary, b"CharProcs", at, budget)? else {
            return Ok(None);
        };
        let Some(procs) = value.value().as_dictionary().cloned() else {
            return Ok(None);
        };
        let mut out = BTreeMap::new();
        for entry in &procs.entries {
            let proc = match document.deref(&entry.value, budget) {
                Deref::Value(v) => match v.object().filter(|o| o.stream.is_some()) {
                    Some(object) => {
                        let object = object.clone();
                        match document.stream(&object, budget) {
                            None => CharProc::Stream { width: None },
                            Some(access) => match document.decode(&access, budget) {
                                Decoded::Data(data) => CharProc::Stream {
                                    width: type3_width(&data.bytes),
                                },
                                Decoded::Invalid { .. } => CharProc::Stream { width: None },
                                _ => CharProc::Unread,
                            },
                        }
                    }
                    None => CharProc::Other,
                },
                Deref::Incomplete(_) => CharProc::Unread,
                _ => continue,
            };
            out.entry(entry.key.clone()).or_insert(proc);
        }
        Ok(Some(out))
    }

    fn cid_to_gid_map(
        &mut self,
        document: &Document<'_>,
        font: &Dictionary,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<CidToGidMap, IncompleteReason> {
        let Some(value) = self.field(document, font, b"CIDToGIDMap", at, budget)? else {
            return Ok(CidToGidMap::Absent);
        };
        if let Some(stream) = value.object().filter(|o| o.stream.is_some()).cloned() {
            let gids = |data: &[u8]| {
                data.chunks(2)
                    .map(|pair| u16::from_be_bytes([pair[0], pair.get(1).copied().unwrap_or(0)]))
                    .collect()
            };
            return Ok(
                match self.read_stream(
                    document,
                    &stream,
                    "a filter of a CIDToGIDMap",
                    budget,
                    gids,
                )? {
                    StreamRead::Read(gids) => CidToGidMap::Stream(gids),
                    StreamRead::Invalid => CidToGidMap::Undecodable,
                    StreamRead::Unread => CidToGidMap::Unread,
                },
            );
        }
        Ok(match &value.value().kind {
            ValueKind::Name(name) if name == b"Identity" => CidToGidMap::Identity,
            _ => CidToGidMap::Malformed,
        })
    }

    fn encoding(
        &mut self,
        document: &Document<'_>,
        font: &Dictionary,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<FontEncoding, IncompleteReason> {
        let Some(value) = self.field(document, font, b"Encoding", at, budget)? else {
            return Ok(FontEncoding::Absent);
        };
        let stream = value.object().filter(|o| o.stream.is_some()).cloned();
        let value = value.value().clone();
        Ok(match (&value.kind, stream) {
            (ValueKind::Name(name), _) => FontEncoding::Name(name.clone()),
            (ValueKind::Dictionary(dictionary), Some(object)) => FontEncoding::Stream {
                object: object.origin.id,
                cmap_name: self.name(document, dictionary, b"CMapName", at, budget)?,
                cid_system_info: self.system_info(document, dictionary, true, at, budget)?,
                dict_wmode: self.number(document, dictionary, b"WMode", at, budget)?,
                use_cmap: self.use_cmap(document, dictionary, at, budget)?,
                program: self.program(document, &object, budget)?,
            },
            (ValueKind::Dictionary(dictionary), None) => FontEncoding::Dictionary {
                base_encoding: self.name(document, dictionary, b"BaseEncoding", at, budget)?,
                differences: self.differences(document, dictionary, at, budget)?,
            },
            _ => FontEncoding::Malformed,
        })
    }

    /// An encoding dictionary's `/Differences`.
    fn differences(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<Differences, IncompleteReason> {
        if matches!(
            dictionary.get(b"Differences"),
            strictpdf_parser::Lookup::Missing
        ) {
            return Ok(Differences::Absent);
        }
        let Some(ValueKind::Array(array)) =
            self.kind(document, dictionary, b"Differences", at, budget)?
        else {
            return Ok(Differences::Other);
        };
        let mut items = Vec::with_capacity(array.len());
        for item in &array {
            items.push(match document.deref(item, budget) {
                Deref::Value(value) => match &value.value().kind {
                    ValueKind::Integer(n) => n
                        .as_i64()
                        .map_or(DifferencesItem::Other, DifferencesItem::Code),
                    ValueKind::Name(name) => DifferencesItem::Name(name.clone()),
                    _ => DifferencesItem::Other,
                },
                Deref::Incomplete(reason) => {
                    self.note(reason)?;
                    DifferencesItem::Other
                }
                _ => DifferencesItem::Other,
            });
        }
        Ok(Differences::Array(items))
    }

    /// Decodes a stream and reads its data with `read`.
    fn read_stream<T>(
        &mut self,
        document: &Document<'_>,
        object: &Arc<ResolvedObject>,
        feature: &'static str,
        budget: &mut WorkBudget,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Result<StreamRead<T>, IncompleteReason> {
        let Some(access) = document.stream(object, budget) else {
            return Ok(StreamRead::Invalid);
        };
        Ok(match document.decode(&access, budget) {
            Decoded::Data(data) => StreamRead::Read(read(&data.bytes)),
            Decoded::Invalid { .. } => StreamRead::Invalid,
            Decoded::Unsupported { .. } => {
                self.note(IncompleteReason::Unsupported { feature })?;
                StreamRead::Unread
            }
            Decoded::Incomplete(reason) => {
                self.note(reason)?;
                StreamRead::Unread
            }
            _ => {
                self.note(IncompleteReason::Unsupported {
                    feature: "unknown decoding outcome",
                })?;
                StreamRead::Unread
            }
        })
    }

    /// The program the font's kind reads (see [`FontProgram`]).
    fn font_program(
        &mut self,
        document: &Document<'_>,
        font_subtype: &NameEntry,
        streams: &[Option<(Arc<ResolvedObject>, NameEntry)>; 3],
        budget: &mut WorkBudget,
    ) -> Result<FontProgram, IncompleteReason> {
        let [file, file2, file3] = streams;
        let is = |name: &[u8]| font_subtype.is(name);
        let plain = |stream: &Option<(Arc<ResolvedObject>, NameEntry)>, reader| {
            stream.as_ref().map(|(s, _)| (s.clone(), reader))
        };
        let file3_as = |accepted: &[(&[u8], Reader)]| {
            let (stream, subtype) = file3.as_ref()?;
            accepted
                .iter()
                .find(|(name, _)| subtype.is(name))
                .map(|&(_, reader)| (stream.clone(), reader))
        };
        let choice = if is(b"Type1") || is(b"MMType1") {
            plain(file, Reader::Type1).or_else(|| {
                file3_as(&[(b"Type1C", Reader::Cff), (b"OpenType", Reader::OpenTypeCff)])
            })
        } else if is(b"TrueType") {
            plain(file2, Reader::Sfnt).or_else(|| plain(file3, Reader::Sfnt))
        } else if is(b"CIDFontType2") {
            plain(file2, Reader::Sfnt).or_else(|| {
                file3_as(&[(b"CIDFontType0C", Reader::Cff), (b"OpenType", Reader::Sfnt)])
            })
        } else if is(b"CIDFontType0") {
            file3_as(&[
                (b"CIDFontType0C", Reader::Cff),
                (b"OpenType", Reader::OpenTypeCff),
            ])
        } else {
            None
        };
        let Some((stream, reader)) = choice else {
            return Ok(FontProgram::None);
        };
        let read = |data: &[u8]| match reader {
            Reader::Sfnt => super::sfnt::read(data).map(FontProgram::TrueType),
            Reader::Type1 => super::type1::read(data).map(FontProgram::Type1),
            Reader::Cff => super::cff::read(data).map(FontProgram::Cff),
            Reader::OpenTypeCff => super::sfnt::cff_table(data)
                .and_then(super::cff::read)
                .map(FontProgram::Cff),
        };
        Ok(
            match self.read_stream(
                document,
                &stream,
                "a filter of an embedded font program",
                budget,
                read,
            )? {
                StreamRead::Read(Ok(program)) => program,
                StreamRead::Read(Err(problem)) => FontProgram::Malformed(problem),
                StreamRead::Invalid => FontProgram::Undecodable,
                StreamRead::Unread => FontProgram::Unread,
            },
        )
    }

    fn use_cmap(
        &mut self,
        document: &Document<'_>,
        cmap: &Dictionary,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<ReferencedCMap, IncompleteReason> {
        let Some(value) = self.field(document, cmap, b"UseCMap", at, budget)? else {
            return Ok(ReferencedCMap::Absent);
        };
        let stream = value
            .object()
            .filter(|o| o.stream.is_some())
            .map(|o| o.origin.id);
        let value = value.value().clone();
        Ok(match (&value.kind, stream) {
            (ValueKind::Name(name), _) => ReferencedCMap::Name(name.clone()),
            (ValueKind::Dictionary(d), Some(object)) => ReferencedCMap::Stream {
                object,
                cmap_name: self.name(document, d, b"CMapName", at, budget)?,
            },
            _ => ReferencedCMap::Malformed,
        })
    }

    fn program(
        &mut self,
        document: &Document<'_>,
        object: &Arc<ResolvedObject>,
        budget: &mut WorkBudget,
    ) -> Result<CMapProgram, IncompleteReason> {
        let Some(access) = document.stream(object, budget) else {
            return Ok(CMapProgram::Invalid);
        };
        Ok(match document.decode(&access, budget) {
            Decoded::Data(data) => read_cmap_program(&data.bytes),
            Decoded::Invalid { .. } => CMapProgram::Invalid,
            Decoded::Unsupported { .. } => {
                self.note(IncompleteReason::Unsupported {
                    feature: "a filter of an embedded CMap",
                })?;
                CMapProgram::Unread
            }
            Decoded::Incomplete(reason) => {
                self.note(reason)?;
                CMapProgram::Unread
            }
            _ => {
                self.note(IncompleteReason::Unsupported {
                    feature: "unknown decoding outcome",
                })?;
                CMapProgram::Unread
            }
        })
    }

    fn descriptor(
        &mut self,
        document: &Document<'_>,
        font: &Dictionary,
        font_subtype: &NameEntry,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<Option<FontDescriptorFact>, IncompleteReason> {
        let Some(value) = self.field(document, font, b"FontDescriptor", at, budget)? else {
            return Ok(None);
        };
        let Some(descriptor) = value.value().as_dictionary().cloned() else {
            return Ok(None);
        };
        let flags = self.number(document, &descriptor, b"Flags", at, budget)?;
        let mut font_file = None;
        let mut streams: [Option<(Arc<ResolvedObject>, NameEntry)>; 3] = Default::default();
        for (i, (key, which)) in [
            (b"FontFile".as_slice(), FontFileKey::FontFile),
            (b"FontFile2", FontFileKey::FontFile2),
            (b"FontFile3", FontFileKey::FontFile3),
        ]
        .into_iter()
        .enumerate()
        {
            let Some(value) = self.field(document, &descriptor, key, at, budget)? else {
                continue;
            };
            let Some(stream) = value.object().filter(|o| o.stream.is_some()).cloned() else {
                continue;
            };
            let subtype = match stream.body.as_dictionary() {
                Some(d) => self.name(document, d, b"Subtype", at, budget)?,
                None => NameEntry::Absent,
            };
            font_file.get_or_insert_with(|| FontFileFact {
                key: which,
                object: stream.origin.id,
                subtype: subtype.clone(),
            });
            streams[i] = Some((stream, subtype));
        }
        let program = self.font_program(document, font_subtype, &streams, budget)?;
        let char_set = match self.kind(document, &descriptor, b"CharSet", at, budget)? {
            Some(ValueKind::String(s)) => Some(glyph_names(&s.bytes)),
            _ => None,
        };
        let cid_set = if font_subtype.is(b"CIDFontType0") || font_subtype.is(b"CIDFontType2") {
            self.cid_set(document, &descriptor, at, budget)?
        } else {
            CidSet::Absent
        };
        let missing_width = self
            .kind(document, &descriptor, b"MissingWidth", at, budget)?
            .and_then(|kind| number_value(&kind));
        Ok(Some(FontDescriptorFact {
            missing_width,
            flags,
            font_file,
            program,
            char_set,
            cid_set,
        }))
    }

    fn cid_set(
        &mut self,
        document: &Document<'_>,
        descriptor: &Dictionary,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<CidSet, IncompleteReason> {
        let Some(value) = self.field(document, descriptor, b"CIDSet", at, budget)? else {
            return Ok(CidSet::Absent);
        };
        let Some(stream) = value.object().filter(|o| o.stream.is_some()).cloned() else {
            return Ok(CidSet::Absent);
        };
        let first = |data: &[u8]| data[..data.len().min(CID_SET_LIMIT)].to_vec();
        Ok(
            match self.read_stream(document, &stream, "a filter of a CIDSet", budget, first)? {
                StreamRead::Read(bytes) => CidSet::Bytes(bytes),
                StreamRead::Invalid => CidSet::Undecodable,
                StreamRead::Unread => CidSet::Unread,
            },
        )
    }
}
