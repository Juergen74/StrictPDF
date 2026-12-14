//! Font dictionaries (ISO 32000-1 §9.6, §9.7, §9.8): every font of a
//! reachable resource dictionary, and the descendant CIDFont of each
//! Type 0 font, with the entries PDF/A reads from the dictionary and its
//! font descriptor.
//!
//! veraPDF reaches fonts through the `Tf` operators that select them; here
//! every font in a reachable resource dictionary counts, used or not
//! (TN0010 A011 treats resources as in use). Of the embedded programs,
//! TrueType and OpenType ones are read (`super::sfnt`); Type 1 and CFF
//! programs are not yet.

use std::collections::HashSet;
use std::sync::Arc;

use strictpdf_core::{IncompleteReason, ObjRef, Provenance, WorkBudget};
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
    /// What the program holds, for the kinds StrictPDF reads.
    pub program: FontProgram,
}

/// An embedded font program, as far as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FontProgram {
    /// A kind StrictPDF does not read yet (Type 1, CFF).
    NotRead,
    /// A TrueType or OpenType program (TrueType and CIDFontType2 fonts).
    Sfnt(SfntFacts),
    /// The program does not read as its kind.
    Malformed(&'static str),
    /// The stream data cannot be decoded.
    Undecodable,
    /// The data was not read (an unsupported filter, a gap); the font
    /// facts are incomplete.
    Unread,
}

impl FontProgram {
    /// Whether the program was read and is well formed (veraPDF's
    /// "parsed"), when that is known.
    pub fn parsed(&self) -> Option<bool> {
        match self {
            Self::Sfnt(_) => Some(true),
            Self::Malformed(_) | Self::Undecodable => Some(false),
            _ => None,
        }
    }
}

/// What a TrueType or OpenType program holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SfntFacts {
    /// CFF outlines (`OTTO`, or a `CFF ` table): not a TrueType program.
    pub cff: bool,
    /// The (platform, encoding) of each `cmap` encoding record.
    pub cmaps: Vec<(u16, u16)>,
    /// `maxp` numGlyphs.
    pub num_glyphs: Option<u16>,
}

impl SfntFacts {
    pub fn has_cmap(&self, platform: u16, encoding: u16) -> bool {
        self.cmaps.contains(&(platform, encoding))
    }
}

/// Entries of a font descriptor (§9.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontDescriptorFact {
    /// `/Flags`, when a number (a real is truncated, as veraPDF reads it).
    pub flags: Option<i64>,
    /// The first of `/FontFile`, `/FontFile2` and `/FontFile3` that is a
    /// stream.
    pub font_file: Option<FontFileFact>,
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
        /// The dictionary has a `/Differences` key.
        differences: bool,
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
    },
    /// The stream data could not be decoded.
    Invalid,
    /// The data was not read (an unsupported filter, a gap); the font
    /// facts are incomplete.
    Unread,
}

/// Reads `/WMode n def` and `/Name usecmap` from a CMap program. Tokens
/// the PDF lexer cannot read end the scan.
pub(crate) fn read_cmap_program(data: &[u8]) -> CMapProgram {
    use strictpdf_parser::lexer::{Lexer, LexerLimits, TokenKind};
    let mut lexer = Lexer::new(data, LexerLimits::default());
    let mut wmode = None;
    let mut usecmap = Vec::new();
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
            _ => {}
        }
        last = [last[1].take(), Some(token.kind)];
    }
    CMapProgram::Read { wmode, usecmap }
}

/// One font dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFact {
    /// The dictionary object; `None` for a direct dictionary.
    pub object: Option<ObjRef>,
    pub role: FontRole,
    /// `/Type`.
    pub type_entry: NameEntry,
    pub subtype: NameEntry,
    pub base_font: NameEntry,
    /// `/FirstChar` and `/LastChar`, when numbers (reals truncated).
    pub first_char: Option<i64>,
    pub last_char: Option<i64>,
    /// The length of `/Widths`, when an array.
    pub widths: Option<usize>,
    pub encoding: FontEncoding,
    /// `/FontDescriptor`, when a dictionary.
    pub descriptor: Option<FontDescriptorFact>,
    /// `/CIDSystemInfo`, when a dictionary; for a Type 0 font, its
    /// descendant's.
    pub cid_system_info: Option<CidSystemInfo>,
    /// `/CIDToGIDMap` (CIDFonts, §9.7.4).
    pub cid_to_gid_map: CidToGidMap,
}

/// A CIDFont's `/CIDToGIDMap` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CidToGidMap {
    /// Absent or null.
    Absent,
    /// The name `Identity`.
    Identity,
    /// A stream.
    Stream,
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
                let fact = self.font(
                    document,
                    dictionary,
                    *object,
                    FontRole::Resource,
                    at,
                    budget,
                )?;
                let mut fact = fact;
                let descendant = if fact.subtype.is(b"Type0") {
                    self.descendant(document, dictionary, at, budget)?
                } else {
                    None
                };
                if let Some((d, _)) = &descendant {
                    fact.cid_system_info.clone_from(&d.cid_system_info);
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
        let id = object.as_ref().map(|o| o.origin.id);
        let at = object.as_ref().map_or(at, |o| o.origin.provenance());
        let fact = self.font(document, dictionary, id, FontRole::Descendant, at, budget)?;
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
        object: Option<ObjRef>,
        role: FontRole,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<FontFact, IncompleteReason> {
        let widths = match self.kind(document, dictionary, b"Widths", at, budget)? {
            Some(ValueKind::Array(items)) => Some(items.len()),
            _ => None,
        };
        let encoding = self.encoding(document, dictionary, at, budget)?;
        let subtype = self.name(document, dictionary, b"Subtype", at, budget)?;
        let descriptor = self.descriptor(document, dictionary, &subtype, at, budget)?;
        Ok(FontFact {
            object,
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
        })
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
        if value.object().is_some_and(|o| o.stream.is_some()) {
            return Ok(CidToGidMap::Stream);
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
                differences: !matches!(
                    dictionary.get(b"Differences"),
                    strictpdf_parser::Lookup::Missing
                ),
            },
            _ => FontEncoding::Malformed,
        })
    }

    fn sfnt_program(
        &mut self,
        document: &Document<'_>,
        object: &Arc<ResolvedObject>,
        budget: &mut WorkBudget,
    ) -> Result<FontProgram, IncompleteReason> {
        let Some(access) = document.stream(object, budget) else {
            return Ok(FontProgram::Undecodable);
        };
        Ok(match document.decode(&access, budget) {
            Decoded::Data(data) => match super::sfnt::read(&data.bytes) {
                Ok(facts) => FontProgram::Sfnt(facts),
                Err(problem) => FontProgram::Malformed(problem),
            },
            Decoded::Invalid { .. } => FontProgram::Undecodable,
            Decoded::Unsupported { .. } => {
                self.note(IncompleteReason::Unsupported {
                    feature: "a filter of an embedded font program",
                })?;
                FontProgram::Unread
            }
            Decoded::Incomplete(reason) => {
                self.note(reason)?;
                FontProgram::Unread
            }
            _ => {
                self.note(IncompleteReason::Unsupported {
                    feature: "unknown decoding outcome",
                })?;
                FontProgram::Unread
            }
        })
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
        for (key, which) in [
            (b"FontFile".as_slice(), FontFileKey::FontFile),
            (b"FontFile2", FontFileKey::FontFile2),
            (b"FontFile3", FontFileKey::FontFile3),
        ] {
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
            // veraPDF reads a TrueType font's FontFile2 or FontFile3, and
            // a CIDFontType2 font's FontFile2 or OpenType FontFile3, with
            // its TrueType parser.
            let true_type = font_subtype.is(b"TrueType");
            let readable = match which {
                FontFileKey::FontFile => false,
                FontFileKey::FontFile2 => true_type || font_subtype.is(b"CIDFontType2"),
                FontFileKey::FontFile3 => {
                    true_type || (font_subtype.is(b"CIDFontType2") && subtype.is(b"OpenType"))
                }
            };
            let program = if readable {
                self.sfnt_program(document, &stream, budget)?
            } else {
                FontProgram::NotRead
            };
            font_file = Some(FontFileFact {
                key: which,
                object: stream.origin.id,
                subtype,
                program,
            });
            break;
        }
        Ok(Some(FontDescriptorFact { flags, font_file }))
    }
}
