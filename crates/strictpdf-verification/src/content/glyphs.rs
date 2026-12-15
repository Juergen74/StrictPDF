//! The glyphs that text-showing operators use, as veraPDF's `GFGlyph`
//! describes them: whether the font program has the glyph, the widths
//! the font dictionary and the program give it, and its name (ISO 19005-3
//! §6.2.11.4.1, §6.2.11.5, §6.2.11.8).
//!
//! Each shown string is split into character codes by the font. Simple
//! fonts (Type 1, TrueType, Type 3) take one byte per code; composite
//! (Type 0) fonts read codes through their CMap and map them to CIDs.
//! Described are simple fonts (TrueType, Type 3, Type 1 with an embedded
//! Type 1 or name-keyed CFF program, and fonts without a usable program)
//! and Type 0 fonts with Identity-H/V or embedded CMaps over TrueType or
//! CFF CIDFonts. Predefined CMaps other than Identity, CID-keyed CFF
//! programs in Type 1 fonts and CFF programs with Type 1 charstrings are
//! not yet, and leave the facts incomplete.

use std::collections::{BTreeMap, HashMap, HashSet};

use strictpdf_core::{Completeness, IncompleteReason};

use super::cff_predefined::{EXPERT_ENCODING, STANDARD_ENCODING, STANDARD_STRINGS};
use super::encodings::{MAC_EXPERT, MAC_OS_ROMAN, MAC_ROMAN, STANDARD, WIN_ANSI};
use super::fonts::{
    CMapMappings, CMapProgram, CffCharset, CffEncoding, CffFacts, CharProc, CidToGidMap,
    Differences, DifferencesItem, FontEncoding, FontFact, FontKey, FontProgram, FontRole,
    ReferencedCMap, SfntFacts, Type1Facts, Width,
};
use super::glyph_list;
use super::text::TextShowFact;
use crate::{Facts, NameEntry, Observation};

/// One glyph a font shows with one rendering mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphFact {
    /// The font dictionary, as [`crate::FontFact::key`] names it.
    pub font: FontKey,
    /// The character code.
    pub code: u32,
    /// The text rendering mode (`Tr`).
    pub rendering_mode: i64,
    /// Whether the font program has the glyph; `None` when the font has no
    /// program that parses (veraPDF's `isGlyphPresent`).
    pub present: Option<bool>,
    /// The width the font dictionary gives the code; `None` as `present`.
    pub width_dictionary: Option<Width>,
    /// The width the font program gives the glyph, in glyph space units
    /// per 1000 em (a Type 3 font's own glyph space); `None` as `present`.
    pub width_program: Option<Width>,
    /// The glyph name, when one is known (veraPDF's `name`).
    pub name: Option<Vec<u8>>,
    /// For a simple TrueType font with a TrueType program: whether ISO
    /// 32000-1 §9.6.6.4 maps the code to a glyph description (a GID other
    /// than 0 within the program) without a mapping the reader chooses.
    /// Stricter than `present`, which follows veraPDF's lookup (code 0
    /// always present, (1,0) tried after (3,1)). `None` for other fonts.
    pub standard_mapping: Option<bool>,
}

const NOTDEF: &[u8] = b".notdef";

/// The glyph facts of every text show.
pub(crate) fn collect(fonts: &Facts<FontFact>, text: &Facts<TextShowFact>) -> Facts<GlyphFact> {
    let all: HashMap<&FontKey, &FontFact> = fonts
        .observations
        .iter()
        .map(|o| (&o.fact.key, &o.fact))
        .collect();
    let resources: HashMap<&FontKey, &FontFact> = fonts
        .observations
        .iter()
        .filter(|o| o.fact.role == FontRole::Resource)
        .map(|o| (&o.fact.key, &o.fact))
        .collect();
    let mut gap: Option<IncompleteReason> = None;
    let mut seen: HashSet<(&FontKey, i64, i64)> = HashSet::new();
    let mut glyphs = Vec::new();
    let mut fonts_cache: HashMap<&FontKey, Option<GlyphFont<'_>>> = HashMap::new();
    for show in &text.observations {
        let Some(&font) = resources.get(&show.fact.font) else {
            // Not a font dictionary of a reachable resource: no glyphs.
            continue;
        };
        let glyph_font = fonts_cache.entry(&show.fact.font).or_insert_with(|| {
            GlyphFont::new(font, &all)
                .map_err(|r| gap.get_or_insert(r))
                .ok()
                .flatten()
        });
        let Some(glyph_font) = glyph_font else {
            continue;
        };
        let mode = show.fact.rendering_mode;
        let mut codes: Vec<i64> = show
            .fact
            .strings
            .iter()
            .flat_map(|string| glyph_font.codes(string))
            .collect();
        codes.sort_unstable();
        codes.dedup();
        for code in codes {
            if !seen.insert((&show.fact.font, code, mode)) {
                continue;
            }
            match glyph_font.glyph(code, mode) {
                Ok(fact) => glyphs.push(Observation {
                    fact,
                    provenance: show.provenance,
                }),
                Err(reason) => {
                    gap.get_or_insert(reason);
                }
            }
        }
    }
    let completeness = match (&fonts.completeness, &text.completeness, gap) {
        (Completeness::Incomplete(reason), _, _) | (_, Completeness::Incomplete(reason), _) => {
            Completeness::Incomplete(reason.clone())
        }
        (_, _, Some(reason)) => Completeness::Incomplete(reason),
        _ => Completeness::Complete,
    };
    Facts {
        observations: glyphs,
        completeness,
    }
}

/// A font whose glyphs are described.
enum GlyphFont<'f> {
    Simple(SimpleFont<'f>),
    Composite(Box<Composite<'f>>),
}

impl<'f> GlyphFont<'f> {
    /// `None` for a font whose glyphs are not described; an error for one
    /// not yet supported.
    fn new(
        font: &'f FontFact,
        all: &HashMap<&FontKey, &'f FontFact>,
    ) -> Result<Option<Self>, IncompleteReason> {
        if font.subtype.is(b"Type0") {
            return Ok(Composite::new(font, all)?.map(|c| Self::Composite(Box::new(c))));
        }
        Ok(SimpleFont::new(font)?.map(Self::Simple))
    }

    /// The character codes of a string.
    fn codes(&self, string: &[u8]) -> Vec<i64> {
        match self {
            Self::Simple(_) => string.iter().map(|&b| i64::from(b)).collect(),
            Self::Composite(c) => c.cmap.codes(string),
        }
    }

    fn glyph(&self, code: i64, mode: i64) -> Result<GlyphFact, IncompleteReason> {
        match self {
            Self::Simple(simple) => simple.glyph(u8::try_from(code).unwrap_or(0), mode),
            Self::Composite(c) => Ok(c.glyph(code, mode)),
        }
    }
}

/// veraPDF's `PDType0Font` for one font: its CMap and its descendant's
/// program.
struct Composite<'f> {
    font: &'f FontFact,
    cid_font: Option<&'f FontFact>,
    cmap: CMapMappings,
    program: CidProgram<'f>,
}

/// The program of a CIDFont, as `PDCIDFont` reads it.
enum CidProgram<'f> {
    /// No program that parses: presence and widths are unknown.
    Invalid,
    /// `CIDFontType2Program`.
    TrueType {
        sfnt: &'f SfntFacts,
        widths: Vec<f32>,
        /// `CIDToGIDMap` GIDs by CID; `None` for the identity.
        map: Option<&'f [u16]>,
    },
    /// `CFFCIDFontProgram`: (CID, GID) pairs and widths by GID.
    CidCff {
        pairs: &'f [(u32, u32)],
        widths: &'f [Width],
    },
    /// A name-keyed CFF program (`CFFType1FontProgram`) read through the
    /// CMap: CIDs other than 0 are GIDs.
    NameCff { cff: Cff<'f>, glyphs: u32 },
}

impl<'f> Composite<'f> {
    fn new(
        font: &'f FontFact,
        all: &HashMap<&FontKey, &'f FontFact>,
    ) -> Result<Option<Self>, IncompleteReason> {
        let Some(mut cmap) = type0_cmap(&font.encoding)? else {
            return Ok(None);
        };
        if cmap.unknown_usecmap {
            return Err(unsupported("glyphs of CMaps that use predefined CMaps"));
        }
        if let FontEncoding::Stream { use_cmap, .. } = &font.encoding {
            match use_cmap {
                ReferencedCMap::Name(name) if is_identity(name) => {
                    cmap.use_cmap(&CMapMappings::identity());
                }
                ReferencedCMap::Name(_) | ReferencedCMap::Stream { .. } => {
                    return Err(unsupported("glyphs of CMaps that use other CMaps"));
                }
                _ => {}
            }
        }
        let cid_font = font
            .descendant
            .as_ref()
            .and_then(|key| all.get(key).copied());
        let program = match cid_font {
            Some(cid_font) => CidProgram::new(cid_font)?,
            None => CidProgram::Invalid,
        };
        Ok(Some(Self {
            font,
            cid_font,
            cmap,
            program,
        }))
    }

    /// `PDCIDFont.getDefaultWidth`: DW, else 1000.
    fn default_width(&self) -> Width {
        self.cid_font
            .and_then(|f| f.default_cid_width)
            .unwrap_or(Width(1000.0))
    }

    /// `PDCIDFont.getWidth`: W for the code's CID, else the default.
    fn dictionary_width(&self, cid: i64) -> Width {
        self.cid_font
            .and_then(|f| f.cid_widths.as_ref())
            .and_then(|w| w.width(cid))
            .unwrap_or_else(|| self.default_width())
    }

    fn glyph(&self, code: i64, mode: i64) -> GlyphFact {
        let cid = self.cmap.cid(code);
        let (present, width_program, name) = match &self.program {
            CidProgram::Invalid => (None, None, None),
            program => {
                let present = program.contains(&self.cmap, code, cid);
                let width = program.width(cid);
                (
                    Some(code == 0 || present),
                    Some(width.unwrap_or_else(|| self.default_width())),
                    (!present).then(|| NOTDEF.to_vec()),
                )
            }
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        GlyphFact {
            font: self.font.key.clone(),
            code: code as u32,
            rendering_mode: mode,
            present,
            width_dictionary: present.map(|_| self.dictionary_width(cid)),
            width_program,
            name,
            standard_mapping: None,
        }
    }
}

fn is_identity(name: &[u8]) -> bool {
    matches!(name, b"Identity-H" | b"Identity-V")
}

/// The CMap a Type 0 font's Encoding gives; `None` when veraPDF has none
/// (no glyphs are then read).
fn type0_cmap(encoding: &FontEncoding) -> Result<Option<CMapMappings>, IncompleteReason> {
    match encoding {
        FontEncoding::Name(name) if is_identity(name) => Ok(Some(CMapMappings::identity())),
        FontEncoding::Name(_) => Err(unsupported(
            "glyphs of predefined CMaps other than Identity-H and Identity-V",
        )),
        FontEncoding::Stream { program, .. } => match program {
            CMapProgram::Read { mappings, .. } => Ok(Some((**mappings).clone())),
            CMapProgram::Unread => Err(unread()),
            _ => Ok(None),
        },
        _ => Ok(None),
    }
}

impl<'f> CidProgram<'f> {
    fn new(cid_font: &'f FontFact) -> Result<Self, IncompleteReason> {
        let type2 = cid_font.subtype.is(b"CIDFontType2");
        let program = cid_font.descriptor.as_ref().map(|d| &d.program);
        Ok(match program {
            None
            | Some(FontProgram::None | FontProgram::Malformed(_) | FontProgram::Undecodable) => {
                Self::Invalid
            }
            Some(FontProgram::Unread) => return Err(unread()),
            Some(FontProgram::TrueType(sfnt)) if type2 => Self::TrueType {
                sfnt,
                widths: true_type_widths(sfnt),
                map: match &cid_font.cid_to_gid_map {
                    CidToGidMap::Stream(gids) => Some(gids),
                    CidToGidMap::Unread => return Err(unread()),
                    CidToGidMap::Undecodable => {
                        return Err(unsupported("glyphs through an undecodable CIDToGIDMap"));
                    }
                    _ => None,
                },
            },
            Some(FontProgram::Cff(facts)) if !type2 => match (&facts.charset, &facts.widths) {
                (CffCharset::Cids(pairs), Some(widths)) => Self::CidCff { pairs, widths },
                (CffCharset::Names(_), Some(_)) => Self::NameCff {
                    cff: Cff::new(facts)?,
                    glyphs: facts.glyphs,
                },
                _ => {
                    return Err(unsupported(
                        "glyphs of CFF programs with Type 1 charstrings or an unknown charset",
                    ));
                }
            },
            Some(_) => return Err(unsupported("glyphs of this CIDFont program kind")),
        })
    }

    /// `glyphIsPresent`.
    fn contains(&self, cmap: &CMapMappings, code: i64, cid: i64) -> bool {
        match self {
            Self::Invalid => false,
            Self::TrueType { sfnt, map, .. } => {
                let in_map = match map {
                    None => true,
                    Some(gids) => usize::try_from(cid).is_ok_and(|c| c < gids.len()),
                };
                cmap.contains_code(code)
                    && cid != 0
                    && in_map
                    && sfnt
                        .num_glyphs
                        .is_some_and(|n| Self::gid(*map, cid) < i64::from(n))
            }
            Self::CidCff { pairs, .. } => {
                cmap.contains_code(code) && cid_gid(pairs, cid).is_some_and(|gid| gid != 0)
            }
            Self::NameCff { cff, glyphs } => {
                if cid != 0 {
                    cid > 0 && cid < i64::from(*glyphs)
                } else {
                    cff.contains_glyph(&cff.glyph_name_of(code))
                }
            }
        }
    }

    /// `CIDToGIDMapping.getGID`.
    fn gid(map: Option<&[u16]>, cid: i64) -> i64 {
        match map {
            None => cid,
            Some(gids) => usize::try_from(cid)
                .ok()
                .and_then(|c| gids.get(c))
                .map_or(0, |&g| i64::from(g)),
        }
    }

    /// `getWidthFromProgram`; `None` for veraPDF's -1.
    fn width(&self, cid: i64) -> Option<Width> {
        #[allow(clippy::float_cmp)]
        let known = |w: &Width| w.0 != -1.0;
        match self {
            Self::Invalid => None,
            Self::TrueType {
                sfnt, widths, map, ..
            } => {
                let gid = Self::gid(*map, cid);
                Some(width_with_check(
                    widths,
                    u32::from(sfnt.glyph_count()),
                    u32::try_from(gid).unwrap_or(u32::MAX),
                ))
            }
            Self::CidCff { pairs, widths } => cid_gid(pairs, cid)
                .and_then(|gid| widths.get(usize::try_from(gid).ok()?))
                .copied()
                .filter(known),
            // CID 0 asks the program by code, which reads it through the
            // same CMap: GID 0.
            Self::NameCff { cff, .. } => usize::try_from(cid)
                .ok()
                .and_then(|g| cff.widths.get(g))
                .copied()
                .filter(known),
        }
    }
}

/// The GID of a CID in a CID-keyed CFF charset.
fn cid_gid(pairs: &[(u32, u32)], cid: i64) -> Option<u32> {
    let cid = u32::try_from(cid).ok()?;
    pairs
        .binary_search_by_key(&cid, |&(c, _)| c)
        .ok()
        .map(|i| pairs[i].1)
}

/// The `hmtx` advances per 1000 em.
fn true_type_widths(sfnt: &SfntFacts) -> Vec<f32> {
    #[allow(clippy::cast_precision_loss)]
    let quotient = 1000f32 / f32::from(sfnt.units_per_em);
    sfnt.advances
        .iter()
        .map(|&a| f32::from(a) * quotient)
        .collect()
}

/// `getWidthWithCheck`.
fn width_with_check(widths: &[f32], glyph_count: u32, gid: u32) -> Width {
    let w = match usize::try_from(gid).ok().and_then(|g| widths.get(g)) {
        Some(&w) => w,
        None if widths.is_empty() => 0.0,
        None if gid < glyph_count => widths[widths.len() - 1],
        None => widths[0],
    };
    Width(f64::from(w))
}

/// veraPDF's `Encoding` of a simple font: a predefined table and, for an
/// encoding dictionary, the Differences.
struct Encoding {
    table: Option<&'static [&'static str; 256]>,
    /// `None` for a name or no encoding at all.
    differences: Option<BTreeMap<u32, Vec<u8>>>,
}

impl Encoding {
    fn empty() -> Self {
        Self {
            table: None,
            differences: None,
        }
    }

    /// The table `new Encoding(ASAtom)` picks.
    fn table_of(name: &[u8]) -> Option<&'static [&'static str; 256]> {
        match name {
            b"MacRomanEncoding" => Some(&MAC_ROMAN),
            b"MacExpertEncoding" => Some(&MAC_EXPERT),
            b"WinAnsiEncoding" => Some(&WIN_ANSI),
            _ => None,
        }
    }

    /// `PDFont.getEncodingMappingFromCOSObject`.
    fn of(encoding: &FontEncoding) -> Self {
        match encoding {
            FontEncoding::Name(name) => Self {
                table: Self::table_of(name),
                differences: None,
            },
            FontEncoding::Dictionary {
                base_encoding,
                differences,
            } => Self {
                table: match base_encoding {
                    NameEntry::Name(name) => Self::table_of(name),
                    _ => None,
                },
                differences: Some(difference_map(differences)),
            },
            _ => Self::empty(),
        }
    }

    fn is_empty(&self) -> bool {
        self.table.is_none()
    }

    /// `Encoding.getName`.
    fn name(&self, code: u8) -> Option<Vec<u8>> {
        let from_table = || self.table.map(|t| t[usize::from(code)].as_bytes().to_vec());
        match &self.differences {
            None => from_table(),
            Some(differences) => differences
                .get(&u32::from(code))
                .cloned()
                .or_else(from_table),
        }
    }
}

/// `PDFont.getDifferencesFromCosEncoding`: integers set the next code,
/// names take codes in turn.
fn difference_map(differences: &Differences) -> BTreeMap<u32, Vec<u8>> {
    let mut map = BTreeMap::new();
    let Differences::Array(items) = differences else {
        return map;
    };
    let mut code: i64 = 0;
    for item in items {
        match item {
            DifferencesItem::Code(n) => code = *n,
            DifferencesItem::Name(name) if code != -1 => {
                if let Ok(key) = u32::try_from(code) {
                    map.insert(key, name.clone());
                }
                code += 1;
            }
            _ => {}
        }
    }
    map
}

/// The standard 14 font names (veraPDF's `STANDARD_FONT_NAMES`).
const STANDARD_14: &[&[u8]] = &[
    b"Courier-Bold",
    b"Courier-BoldOblique",
    b"Courier",
    b"Courier-Oblique",
    b"Helvetica",
    b"Helvetica-Bold",
    b"Helvetica-BoldOblique",
    b"Helvetica-Oblique",
    b"Symbol",
    b"Times-Bold",
    b"Times-BoldItalic",
    b"Times-Italic",
    b"Times-Roman",
    b"ZapfDingbats",
];

/// What a simple font's program offers for its glyphs.
enum Program<'f> {
    /// No program that parses (veraPDF's `fontProgramIsInvalid`): presence
    /// and widths are unknown. `object` says whether a program object
    /// exists at all (a TrueType font names glyphs through it).
    Invalid {
        object: bool,
    },
    TrueType(Box<TrueType<'f>>),
    Type1(&'f Type1Facts),
    Cff(Cff<'f>),
    Type3(&'f BTreeMap<Vec<u8>, CharProc>),
    /// A Type 3 font without `/CharProcs`: no glyph is present.
    Type3Empty,
}

struct SimpleFont<'f> {
    font: &'f FontFact,
    encoding: Encoding,
    program: Program<'f>,
    true_type: bool,
}

impl<'f> SimpleFont<'f> {
    /// `None` for a font whose glyphs are not described (not a simple
    /// font veraPDF knows); an error for one not yet supported.
    fn new(font: &'f FontFact) -> Result<Option<Self>, IncompleteReason> {
        let NameEntry::Name(subtype) = &font.subtype else {
            return Ok(None);
        };
        let program = font.descriptor.as_ref().map(|d| &d.program);
        let symbolic = font.descriptor.as_ref().is_some_and(|d| d.symbolic());
        let (program, true_type) = match subtype.as_slice() {
            b"Type3" => (
                match &font.char_procs {
                    Some(procs) => Program::Type3(procs),
                    None => Program::Type3Empty,
                },
                false,
            ),
            b"TrueType" => (
                match program {
                    None | Some(FontProgram::None) => Program::Invalid { object: false },
                    Some(FontProgram::TrueType(sfnt)) => {
                        match TrueType::new(sfnt, symbolic, &font.encoding) {
                            Some(tt) => Program::TrueType(Box::new(tt)),
                            // The program cannot take the encoding.
                            None => Program::Invalid { object: true },
                        }
                    }
                    Some(FontProgram::Malformed(_) | FontProgram::Undecodable) => {
                        Program::Invalid { object: true }
                    }
                    Some(FontProgram::Unread) => return Err(unread()),
                    Some(_) => return Err(unsupported("glyphs of OpenType CFF programs")),
                },
                true,
            ),
            b"Type1" | b"MMType1" => (
                match program {
                    None | Some(FontProgram::None) => Program::Invalid { object: false },
                    Some(FontProgram::Malformed(_) | FontProgram::Undecodable) => {
                        Program::Invalid { object: true }
                    }
                    Some(FontProgram::Unread) => return Err(unread()),
                    Some(FontProgram::Type1(t)) => Program::Type1(t),
                    Some(FontProgram::Cff(cff)) => Program::Cff(Cff::new(cff)?),
                    Some(_) => {
                        return Err(unsupported("glyphs of TrueType programs in Type 1 fonts"));
                    }
                },
                false,
            ),
            _ => return Ok(None),
        };
        let mut encoding = Encoding::of(&font.encoding);
        // A standard 14 Type 1 font without a descriptor takes the
        // encoding scheme of its metrics when its own has no table.
        if !true_type
            && subtype != b"Type3"
            && font.descriptor.is_none()
            && encoding.is_empty()
            && let NameEntry::Name(base) = &font.base_font
            && STANDARD_14.contains(&base.as_slice())
        {
            let standard = !matches!(base.as_slice(), b"Symbol" | b"ZapfDingbats");
            encoding = Encoding {
                table: standard.then_some(&STANDARD),
                differences: Some(match &font.encoding {
                    FontEncoding::Dictionary { differences, .. } => difference_map(differences),
                    _ => BTreeMap::new(),
                }),
            };
        }
        // ISO 32000-1 §9.6.6.4: a symbolic TrueType font ignores Encoding.
        if true_type && symbolic {
            encoding = Encoding::empty();
        }
        Ok(Some(Self {
            font,
            encoding,
            program,
            true_type,
        }))
    }

    fn glyph(&self, code: u8, mode: i64) -> Result<GlyphFact, IncompleteReason> {
        let mut name = self.encoding.name(code);
        let (present, width_program) = match &self.program {
            Program::Invalid { .. } => (None, None),
            Program::TrueType(tt) => (
                Some(code == 0 || tt.contains_code(code)),
                Some(tt.width(code)),
            ),
            Program::Type1(t) => (
                Some(
                    code == 0
                        || name.as_deref().map_or_else(
                            || type1_contains_code(t, code),
                            |n| type1_contains_glyph(t, n),
                        ),
                ),
                Some(
                    match &name {
                        Some(n) => t.widths.get(n),
                        None => t.encoding.get(&code).and_then(|n| t.widths.get(n)),
                    }
                    .map_or_else(
                        || self.default_width(),
                        |&w| {
                            #[allow(clippy::cast_precision_loss)]
                            Width(w as f64)
                        },
                    ),
                ),
            ),
            Program::Cff(cff) => (
                Some(
                    code == 0
                        || cff
                            .contains_glyph(&name.clone().unwrap_or_else(|| cff.glyph_name(code))),
                ),
                Some(
                    match &name {
                        Some(n) => cff.width_of_name(n),
                        None => cff.width(code),
                    }
                    .unwrap_or_else(|| self.default_width()),
                ),
            ),
            Program::Type3Empty => (Some(false), Some(self.default_width())),
            Program::Type3(procs) => {
                let proc = name.as_ref().and_then(|n| procs.get(n));
                let width = match proc {
                    Some(CharProc::Unread) => return Err(unread()),
                    Some(CharProc::Stream { width: Some(w) }) => *w,
                    _ => self.default_width(),
                };
                (Some(proc.is_some()), Some(width))
            }
        };
        let width_dictionary = present.map(|_| self.dictionary_width(code));
        if name.is_none() && self.true_type {
            name = match &self.program {
                Program::TrueType(tt) => tt
                    .glyph_name(code)
                    .or_else(|| (!tt.contains_code(code)).then(|| NOTDEF.to_vec())),
                Program::Invalid { object: true } => self.invalid_true_type_name(),
                _ if code == 0 => Some(NOTDEF.to_vec()),
                _ => None,
            };
        }
        Ok(GlyphFact {
            font: self.font.key.clone(),
            code: u32::from(code),
            rendering_mode: mode,
            present,
            width_dictionary,
            width_program,
            name,
            standard_mapping: match &self.program {
                Program::TrueType(tt) => Some(tt.standard_gid(code).is_some()),
                _ => None,
            },
        })
    }

    /// A TrueType program object that did not parse: without its encoding
    /// array, `getGlyphName` answers " " for a symbolic font or one without
    /// Encoding, else nothing, and `containsCode` is false.
    fn invalid_true_type_name(&self) -> Option<Vec<u8>> {
        let symbolic = self.font.descriptor.as_ref().is_some_and(|d| d.symbolic());
        if symbolic || matches!(self.font.encoding, FontEncoding::Absent) {
            Some(b" ".to_vec())
        } else {
            Some(NOTDEF.to_vec())
        }
    }

    /// `PDFont.getDefaultWidth`: MissingWidth, else 0.
    fn default_width(&self) -> Width {
        self.font
            .descriptor
            .as_ref()
            .and_then(|d| d.missing_width)
            .unwrap_or(Width(0.0))
    }

    /// `PDFont.getWidth`, with a missing value read as 0.
    fn dictionary_width(&self, code: u8) -> Width {
        let code = i64::from(code);
        if let (Some(widths), Some(first), Some(last)) =
            (&self.font.widths, self.font.first_char, self.font.last_char)
            && !widths.is_empty()
            && code >= first
            && code <= last
        {
            return usize::try_from(code - first)
                .ok()
                .and_then(|i| widths.get(i).copied().flatten())
                .unwrap_or(Width(0.0));
        }
        self.default_width()
    }
}

/// veraPDF's `TrueTypeFontProgram` for one font.
struct TrueType<'f> {
    sfnt: &'f SfntFacts,
    /// The glyph names by code for a non-symbolic font with Encoding.
    names: Option<[&'f [u8]; 256]>,
    /// The program widths by GID, per 1000 em.
    widths: Vec<f32>,
}

impl<'f> TrueType<'f> {
    /// `None` when veraPDF cannot build the encoding array (an Encoding
    /// name other than MacRoman and WinAnsi, or another value), which
    /// fails the program's parsing.
    fn new(sfnt: &'f SfntFacts, symbolic: bool, encoding: &'f FontEncoding) -> Option<Self> {
        let names = if symbolic || matches!(encoding, FontEncoding::Absent) {
            None
        } else {
            Some(encoding_array(encoding)?)
        };
        Some(Self {
            sfnt,
            names,
            widths: true_type_widths(sfnt),
        })
    }

    fn glyph_count(&self) -> u32 {
        u32::from(self.sfnt.glyph_count())
    }

    /// `getWidthWithCheck`.
    fn width_of_gid(&self, gid: u32) -> Width {
        width_with_check(&self.widths, self.glyph_count(), gid)
    }

    fn subtable_gid(&self, platform: u16, encoding: u16, code: u32) -> Option<u32> {
        self.sfnt
            .subtable(platform, encoding)
            .map(|s| s.mapping.get(&code).copied().map_or(0, u32::from))
    }

    /// The (3,0) lookup: the code under the high byte of the sample code,
    /// when that is 0x00, 0xF0, 0xF1 or 0xF2. `None` without such a
    /// subtable; `Some(None)` when the code is not mapped that way.
    fn lookup_30(&self, code: u8) -> Option<Option<u16>> {
        let cmap = self.sfnt.subtable(3, 0)?;
        // Without a sample code veraPDF's mask is 0xFF00 (of -1).
        let high = cmap.sample.map_or(0xFF00, |s| s & 0xFF00);
        Some(
            matches!(high, 0x0000 | 0xF000 | 0xF100 | 0xF200)
                .then(|| cmap.mapping.get(&(high + u32::from(code))).copied())
                .flatten(),
        )
    }

    /// The first subtable that maps `code` (`TrueTypeCmapTable.getGID`).
    fn any_gid(&self, code: u32) -> u32 {
        self.sfnt
            .subtables
            .iter()
            .find_map(|s| s.mapping.get(&code))
            .map_or(0, |&g| u32::from(g))
    }

    /// `getGidFromCMaps`: (3,1) by the name's Unicode, then (1,0) by its
    /// Mac OS Roman code.
    fn gid_from_cmaps(&self, name: &[u8]) -> u32 {
        // A name outside the list has code -1, mapped by no subtable.
        if let Some(unicode) = glyph_list::unicode(name)
            && let Some(gid) = self.subtable_gid(3, 1, unicode)
            && gid != 0
        {
            return gid;
        }
        if self.sfnt.subtable(1, 0).is_some()
            && let Ok(i) = MAC_OS_ROMAN.binary_search_by(|(n, _)| n.as_bytes().cmp(name))
        {
            return self
                .subtable_gid(1, 0, u32::from(MAC_OS_ROMAN[i].1))
                .unwrap_or(0);
        }
        0
    }

    fn gid_from_post(&self, name: &[u8]) -> u32 {
        self.sfnt
            .post_names
            .as_ref()
            .and_then(|p| p.get(name))
            .map_or(0, |&g| u32::from(g))
    }

    /// The glyph ISO 32000-1 §9.6.6.4 selects for `code`, without the
    /// mapping a reader may choose when those steps fail. With an encoding
    /// table: the glyph name through (3,1) by its Unicode value, or, only
    /// without a (3,1) subtable, through (1,0) by its Mac OS Roman code;
    /// then the `post` table. Without one (symbolic, or no Encoding):
    /// (3,0) in the range of its codes, or, only without a (3,0) subtable,
    /// (1,0).
    fn standard_gid(&self, code: u8) -> Option<u32> {
        let gid = match &self.names {
            Some(names) => {
                let name = names[usize::from(code)];
                let by_cmap = if self.sfnt.subtable(3, 1).is_some() {
                    glyph_list::unicode(name).and_then(|u| self.subtable_gid(3, 1, u))
                } else if self.sfnt.subtable(1, 0).is_some() {
                    MAC_OS_ROMAN
                        .binary_search_by(|(n, _)| n.as_bytes().cmp(name))
                        .ok()
                        .and_then(|i| self.subtable_gid(1, 0, u32::from(MAC_OS_ROMAN[i].1)))
                } else {
                    None
                };
                match by_cmap.filter(|&gid| gid != 0) {
                    Some(gid) => gid,
                    None => self.gid_from_post(name),
                }
            }
            None => match self.lookup_30(code) {
                Some(found) => found.map_or(0, u32::from),
                None => self.subtable_gid(1, 0, u32::from(code)).unwrap_or(0),
            },
        };
        (gid != 0 && gid < self.glyph_count()).then_some(gid)
    }

    /// `containsCode`.
    fn contains_code(&self, code: u8) -> bool {
        match &self.names {
            Some(names) => {
                let glyph = names[usize::from(code)];
                if glyph == NOTDEF {
                    return false;
                }
                let mut gid = self.gid_from_cmaps(glyph);
                if gid == 0 {
                    gid = self.gid_from_post(glyph);
                }
                gid > 0 && gid < self.glyph_count()
            }
            None => match self.lookup_30(code) {
                Some(found) => found.is_some_and(|gid| gid != 0),
                None => self
                    .sfnt
                    .subtable(1, 0)
                    .and_then(|s| s.mapping.get(&u32::from(code)))
                    .is_some_and(|&gid| gid != 0),
            },
        }
    }

    /// `getWidth(int)`.
    fn width(&self, code: u8) -> Width {
        match &self.names {
            Some(names) => {
                let glyph = names[usize::from(code)];
                match self.width_of_name(glyph) {
                    Some(width) => width,
                    None if self.sfnt.cmaps.is_empty() && self.sfnt.subtables.is_empty() => {
                        Width(0.0)
                    }
                    None => self.width_of_gid(self.any_gid(u32::from(code))),
                }
            }
            None => {
                if let Some(Some(gid)) = self.lookup_30(code)
                    && gid != 0
                {
                    return self.width_of_gid(u32::from(gid));
                }
                if let Some(gid) = self.subtable_gid(1, 0, u32::from(code)) {
                    return self.width_of_gid(gid);
                }
                if self.sfnt.subtables.is_empty() {
                    return Width(0.0);
                }
                self.width_of_gid(self.any_gid(u32::from(code)))
            }
        }
    }

    /// `getWidth(String)`: `None` (veraPDF's -1) without a cmap subtable
    /// or a `post` name for the glyph.
    fn width_of_name(&self, name: &[u8]) -> Option<Width> {
        let mut gid = self.gid_from_cmaps(name);
        if gid == 0 {
            gid = self.gid_from_post(name);
        }
        let mapped = !self.sfnt.cmaps.is_empty()
            || self
                .sfnt
                .post_names
                .as_ref()
                .is_some_and(|p| p.contains_key(name));
        mapped.then(|| self.width_of_gid(gid))
    }

    /// `getGlyphName`: the encoding array's name, or " " (veraPDF's "do
    /// not check") for a symbolic font or one without Encoding.
    fn glyph_name(&self, code: u8) -> Option<Vec<u8>> {
        match &self.names {
            Some(names) => Some(names[usize::from(code)].to_vec()),
            None => Some(b" ".to_vec()),
        }
    }
}

/// `Type1FontProgram.containsGlyph`: a charstring other than `.notdef`.
fn type1_contains_glyph(t: &Type1Facts, name: &[u8]) -> bool {
    name != NOTDEF && t.widths.contains_key(name)
}

/// `Type1FontProgram.containsCode`, through the built-in encoding.
fn type1_contains_code(t: &Type1Facts, code: u8) -> bool {
    t.encoding
        .get(&code)
        .is_some_and(|name| type1_contains_glyph(t, name))
}

/// veraPDF's `CFFType1FontProgram` for one font.
struct Cff<'f> {
    names: &'f [Vec<u8>],
    /// GIDs by glyph name (the last GID of a repeated name).
    gids: HashMap<&'f [u8], usize>,
    widths: &'f [Width],
    encoding: &'f CffEncoding,
}

impl<'f> Cff<'f> {
    fn new(facts: &'f CffFacts) -> Result<Self, IncompleteReason> {
        let (CffCharset::Names(names), Some(encoding)) = (&facts.charset, &facts.encoding) else {
            return Err(unsupported(
                "glyphs of CID-keyed CFF programs in Type 1 fonts",
            ));
        };
        let Some(widths) = &facts.widths else {
            return Err(unsupported(
                "glyphs of CFF programs with Type 1 charstrings",
            ));
        };
        let mut gids = HashMap::from([(NOTDEF, 0)]);
        for (gid, name) in names.iter().enumerate() {
            gids.insert(name.as_slice(), gid);
        }
        Ok(Self {
            names,
            gids,
            widths,
            encoding,
        })
    }

    /// `getGlyphName`.
    fn glyph_name(&self, code: u8) -> Vec<u8> {
        let code = usize::from(code);
        let standard = |sid: u16| STANDARD_STRINGS[usize::from(sid)].as_bytes().to_vec();
        match self.encoding {
            CffEncoding::Standard => standard(STANDARD_ENCODING[code]),
            CffEncoding::Expert => standard(EXPERT_ENCODING[code]),
            CffEncoding::Custom(gids) => gids
                .get(code)
                .and_then(|&gid| self.names.get(usize::from(gid)))
                .map_or_else(|| NOTDEF.to_vec(), Clone::clone),
        }
    }

    /// `getGlyphName` for a code of any size: `.notdef` outside 0-255.
    fn glyph_name_of(&self, code: i64) -> Vec<u8> {
        u8::try_from(code).map_or_else(|_| NOTDEF.to_vec(), |c| self.glyph_name(c))
    }

    /// `containsGlyph`: the charset has the name (`.notdef` always).
    fn contains_glyph(&self, name: &[u8]) -> bool {
        self.gids.contains_key(name)
    }

    /// `getWidthByGID`: GID 0 for an unknown GID; `None` for veraPDF's -1.
    fn width_of_gid(&self, gid: Option<usize>) -> Option<Width> {
        let gid = gid.filter(|&g| g < self.widths.len()).unwrap_or(0);
        #[allow(clippy::float_cmp)]
        self.widths.get(gid).copied().filter(|w| w.0 != -1.0)
    }

    /// `getWidth(String)`.
    fn width_of_name(&self, name: &[u8]) -> Option<Width> {
        self.width_of_gid(self.gids.get(name).copied())
    }

    /// `getWidth(int)`.
    fn width(&self, code: u8) -> Option<Width> {
        match self.encoding {
            CffEncoding::Custom(gids) => {
                self.width_of_gid(gids.get(usize::from(code)).map(|&g| usize::from(g)))
            }
            _ => self.width_of_name(&self.glyph_name(code)),
        }
    }
}

/// `createCIDToNameTable`: the encoding's table with Differences applied,
/// and `.notdef` entries replaced by StandardEncoding's; `None` for an
/// Encoding veraPDF rejects.
fn encoding_array(encoding: &FontEncoding) -> Option<[&[u8]; 256]> {
    let mut names: [&[u8]; 256] = [NOTDEF; 256];
    let fill = |names: &mut [&[u8]; 256], table: &'static [&'static str; 256]| {
        for (slot, name) in names.iter_mut().zip(table.iter()) {
            *slot = name.as_bytes();
        }
    };
    match encoding {
        FontEncoding::Name(name) => match name.as_slice() {
            b"MacRomanEncoding" => fill(&mut names, &MAC_ROMAN),
            b"WinAnsiEncoding" => fill(&mut names, &WIN_ANSI),
            _ => return None,
        },
        FontEncoding::Dictionary {
            base_encoding,
            differences,
        } => {
            let table: &'static [&'static str; 256] = match base_encoding {
                NameEntry::Name(n) if n == b"WinAnsiEncoding" => &WIN_ANSI,
                NameEntry::Name(n) if n == b"MacRomanEncoding" => &MAC_ROMAN,
                NameEntry::Name(n) if n == b"MacExpertEncoding" => &MAC_EXPERT,
                _ => &STANDARD,
            };
            fill(&mut names, table);
            if let Differences::Array(items) = differences {
                let mut code: i64 = 0;
                for item in items {
                    match item {
                        DifferencesItem::Code(n) => code = *n,
                        DifferencesItem::Name(name) if code != -1 => {
                            if let Some(slot) =
                                usize::try_from(code).ok().and_then(|c| names.get_mut(c))
                            {
                                *slot = name.as_slice();
                            }
                            code += 1;
                        }
                        _ => {}
                    }
                }
            }
            for (slot, standard) in names.iter_mut().zip(STANDARD.iter()) {
                if *slot == NOTDEF {
                    *slot = standard.as_bytes();
                }
            }
        }
        _ => return None,
    }
    Some(names)
}

fn unread() -> IncompleteReason {
    IncompleteReason::Unsupported {
        feature: "unread glyph data",
    }
}

fn unsupported(feature: &'static str) -> IncompleteReason {
    IncompleteReason::Unsupported { feature }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::fonts::{CidSet, CmapSubtable, FontDescriptorFact};
    use strictpdf_core::ObjRef;

    fn name(n: &str) -> NameEntry {
        NameEntry::Name(n.as_bytes().to_vec())
    }

    fn font(subtype: &str, encoding: FontEncoding, program: Option<FontProgram>) -> FontFact {
        FontFact {
            object: None,
            key: FontKey::Object(ObjRef {
                num: 5,
                generation: 0,
            }),
            descendant: None,
            role: FontRole::Resource,
            type_entry: name("Font"),
            subtype: name(subtype),
            base_font: name("Helvetica"),
            first_char: Some(65),
            last_char: Some(66),
            widths: Some(vec![Some(Width(500.0)), None]),
            encoding,
            descriptor: program.map(|program| FontDescriptorFact {
                flags: Some(32),
                font_file: None,
                program,
                char_set: None,
                cid_set: CidSet::Absent,
                missing_width: None,
                fs_type: None,
            }),
            cid_system_info: None,
            cid_to_gid_map: CidToGidMap::Absent,
            char_procs: None,
            cid_widths: None,
            default_cid_width: None,
        }
    }

    fn sfnt(subtables: Vec<CmapSubtable>) -> FontProgram {
        FontProgram::TrueType(SfntFacts {
            cff: false,
            cmaps: subtables.iter().map(|s| (s.platform, s.encoding)).collect(),
            num_glyphs: Some(3),
            h_metrics: 3,
            units_per_em: 2000,
            advances: vec![0, 1000, 1200],
            subtables,
            post_names: None,
        })
    }

    fn subtable(platform: u16, encoding: u16, pairs: &[(u32, u16)]) -> CmapSubtable {
        CmapSubtable {
            platform,
            encoding,
            mapping: pairs.iter().copied().collect(),
            sample: pairs.first().map(|p| p.0),
        }
    }

    fn glyph(f: &FontFact, code: u8) -> GlyphFact {
        SimpleFont::new(f).unwrap().unwrap().glyph(code, 0).unwrap()
    }

    #[test]
    fn non_symbolic_truetype_glyphs_go_through_glyph_names() {
        let f = font(
            "TrueType",
            FontEncoding::Name(b"WinAnsiEncoding".to_vec()),
            Some(sfnt(vec![subtable(3, 1, &[(0x41, 1)])])),
        );
        let a = glyph(&f, 0x41);
        assert_eq!(a.present, Some(true));
        assert_eq!(a.width_program, Some(Width(500.0)));
        assert_eq!(a.width_dictionary, Some(Width(500.0)));
        assert_eq!(a.name.as_deref(), Some(b"A".as_slice()));
        // "B" is not in the program; its dictionary width is not a number.
        let b = glyph(&f, 0x42);
        assert_eq!(b.present, Some(false));
        assert_eq!(b.width_dictionary, Some(Width(0.0)));
        // A control code is .notdef in WinAnsiEncoding (veraPDF maps the
        // unused 0x81 to bullet).
        assert_eq!(glyph(&f, 0x01).name.as_deref(), Some(NOTDEF));
        assert_eq!(glyph(&f, 0x81).name.as_deref(), Some(b"bullet".as_slice()));
        // Code 0 always counts as present.
        assert_eq!(glyph(&f, 0).present, Some(true));
        // ISO 32000-1 §9.6.6.4 maps A only; code 0 has no exemption.
        assert_eq!(a.standard_mapping, Some(true));
        assert_eq!(b.standard_mapping, Some(false));
        assert_eq!(glyph(&f, 0).standard_mapping, Some(false));
    }

    #[test]
    fn the_standard_truetype_mapping_has_no_fallbacks() {
        // With a (3,1) subtable the (1,0) subtable is not consulted, though
        // veraPDF finds the glyph there.
        let f = font(
            "TrueType",
            FontEncoding::Name(b"WinAnsiEncoding".to_vec()),
            Some(sfnt(vec![
                subtable(3, 1, &[(0x41, 1)]),
                subtable(1, 0, &[(0x42, 2)]),
            ])),
        );
        let b = glyph(&f, 0x42);
        assert_eq!(b.present, Some(true));
        assert_eq!(b.standard_mapping, Some(false));
        // Without (3,1), (1,0) by the Mac OS Roman code.
        let f = font(
            "TrueType",
            FontEncoding::Name(b"WinAnsiEncoding".to_vec()),
            Some(sfnt(vec![subtable(1, 0, &[(0x42, 2)])])),
        );
        assert_eq!(glyph(&f, 0x42).standard_mapping, Some(true));
        // A symbolic font with (3,0) does not fall back to (1,0).
        let mut f = font(
            "TrueType",
            FontEncoding::Absent,
            Some(sfnt(vec![
                subtable(3, 0, &[(0xF020, 2)]),
                subtable(1, 0, &[(0x21, 1)]),
            ])),
        );
        f.descriptor.as_mut().unwrap().flags = Some(4);
        assert_eq!(glyph(&f, 0x20).standard_mapping, Some(true));
        assert_eq!(glyph(&f, 0x21).standard_mapping, Some(false));
    }

    #[test]
    fn symbolic_truetype_glyphs_go_through_the_30_subtable() {
        let mut f = font(
            "TrueType",
            FontEncoding::Absent,
            Some(sfnt(vec![subtable(3, 0, &[(0xF020, 2), (0xF021, 0)])])),
        );
        f.descriptor.as_mut().unwrap().flags = Some(4);
        let space = glyph(&f, 0x20);
        assert_eq!(space.present, Some(true));
        assert_eq!(space.width_program, Some(Width(600.0)));
        assert_eq!(space.name.as_deref(), Some(b" ".as_slice()));
        assert_eq!(glyph(&f, 0x21).present, Some(false));
        assert_eq!(glyph(&f, 0x22).present, Some(false));
    }

    #[test]
    fn type3_glyphs_are_the_char_procs() {
        let mut f = font(
            "Type3",
            FontEncoding::Dictionary {
                base_encoding: NameEntry::Absent,
                differences: Differences::Array(vec![
                    DifferencesItem::Code(65),
                    DifferencesItem::Name(b"a".to_vec()),
                    DifferencesItem::Name(b"b".to_vec()),
                ]),
            },
            None,
        );
        f.char_procs = Some(BTreeMap::from([(
            b"a".to_vec(),
            CharProc::Stream {
                width: Some(Width(700.0)),
            },
        )]));
        let a = glyph(&f, 65);
        assert_eq!(a.present, Some(true));
        assert_eq!(
            (a.width_dictionary, a.width_program),
            (Some(Width(500.0)), Some(Width(700.0)))
        );
        let b = glyph(&f, 66);
        assert_eq!(b.present, Some(false));
        assert_eq!(b.width_program, Some(Width(0.0)));
        // A code without a name.
        assert_eq!(glyph(&f, 67).name, None);
        f.char_procs = Some(BTreeMap::from([(b"a".to_vec(), CharProc::Unread)]));
        assert!(SimpleFont::new(&f).unwrap().unwrap().glyph(65, 0).is_err());
    }

    #[test]
    fn unembedded_fonts_have_names_only() {
        // A standard 14 font without a descriptor: StandardEncoding.
        let f = font("Type1", FontEncoding::Absent, None);
        let a = glyph(&f, 0x41);
        assert_eq!(
            (a.present, a.width_dictionary, a.width_program),
            (None, None, None)
        );
        assert_eq!(a.name.as_deref(), Some(b"A".as_slice()));
        assert_eq!(glyph(&f, 0x80).name.as_deref(), Some(NOTDEF));
        // An unembedded TrueType font: code 0 is .notdef.
        let tt = font("TrueType", FontEncoding::Absent, Some(FontProgram::None));
        assert_eq!(glyph(&tt, 0).name.as_deref(), Some(NOTDEF));
        assert_eq!(glyph(&tt, 1).name, None);
    }

    #[test]
    fn type1_glyphs_go_through_names_then_the_built_in_encoding() {
        let program = FontProgram::Type1(Type1Facts {
            glyphs: vec![NOTDEF.to_vec(), b"A".to_vec(), b"C".to_vec()],
            widths: BTreeMap::from([
                (NOTDEF.to_vec(), 250),
                (b"A".to_vec(), 500),
                (b"C".to_vec(), 600),
            ]),
            encoding: BTreeMap::from([(67, b"C".to_vec()), (68, b"D".to_vec())]),
        });
        let f = font(
            "Type1",
            FontEncoding::Name(b"WinAnsiEncoding".to_vec()),
            Some(program.clone()),
        );
        let a = glyph(&f, 65);
        assert_eq!(
            (a.present, a.width_program, a.width_dictionary),
            (Some(true), Some(Width(500.0)), Some(Width(500.0)))
        );
        // Not in the program: the width is MissingWidth (here 0).
        let b = glyph(&f, 66);
        assert_eq!(
            (b.present, b.width_program),
            (Some(false), Some(Width(0.0)))
        );
        // Without Encoding, the program's own encoding names the glyph.
        let f = font("Type1", FontEncoding::Absent, Some(program));
        let c = glyph(&f, 67);
        assert_eq!(
            (c.present, c.width_program, c.name),
            (Some(true), Some(Width(600.0)), None)
        );
        assert_eq!(glyph(&f, 68).present, Some(false));
        assert_eq!(glyph(&f, 0).present, Some(true));
    }

    #[test]
    fn cff_glyphs_go_through_the_charset() {
        let mut gids = vec![0u16; 256];
        gids[65] = 1;
        let cff = |encoding| {
            FontProgram::Cff(CffFacts {
                glyphs: 3,
                charset: CffCharset::Names(vec![NOTDEF.to_vec(), b"A".to_vec(), b"B".to_vec()]),
                encoding: Some(encoding),
                widths: Some(vec![Width(250.0), Width(500.0), Width(700.0)]),
            })
        };
        let f = font(
            "Type1",
            FontEncoding::Absent,
            Some(cff(CffEncoding::Custom(gids))),
        );
        let a = glyph(&f, 65);
        assert_eq!(
            (a.present, a.width_program),
            (Some(true), Some(Width(500.0)))
        );
        // A code the encoding leaves out is GID 0, .notdef, which veraPDF
        // counts as present.
        let b = glyph(&f, 66);
        assert_eq!(
            (b.present, b.width_program),
            (Some(true), Some(Width(250.0)))
        );
        // With a PDF encoding, glyph names decide; an unknown name has
        // the width of GID 0.
        let f = font(
            "Type1",
            FontEncoding::Name(b"WinAnsiEncoding".to_vec()),
            Some(cff(CffEncoding::Standard)),
        );
        let b = glyph(&f, 66);
        assert_eq!(
            (b.present, b.width_program),
            (Some(true), Some(Width(700.0)))
        );
        let c = glyph(&f, 67);
        assert_eq!(
            (c.present, c.width_program),
            (Some(false), Some(Width(250.0)))
        );
        // The predefined Standard encoding names code 65 "A".
        let f = font(
            "Type1",
            FontEncoding::Absent,
            Some(cff(CffEncoding::Standard)),
        );
        assert_eq!(glyph(&f, 65).width_program, Some(Width(500.0)));
    }

    /// A Type 0 font (key 5) with `encoding` and its descendant (key 7)
    /// of `subtype` with `program`.
    fn type0(encoding: FontEncoding, subtype: &str, program: FontProgram) -> (FontFact, FontFact) {
        let mut parent = font("Type0", encoding, None);
        let mut child = font(subtype, FontEncoding::Absent, Some(program));
        child.key = FontKey::Object(ObjRef {
            num: 7,
            generation: 0,
        });
        child.role = FontRole::Descendant;
        child.cid_widths = Some(crate::content::fonts::CidWidths {
            singles: BTreeMap::from([(1, Width(500.0))]),
            ranges: Vec::new(),
        });
        parent.descendant = Some(child.key.clone());
        (parent, child)
    }

    fn composite<'f>(parent: &'f FontFact, child: &'f FontFact) -> Composite<'f> {
        let all = HashMap::from([(&parent.key, parent), (&child.key, child)]);
        Composite::new(parent, &all).unwrap().unwrap()
    }

    #[test]
    fn cmaps_split_strings_into_codes() {
        let identity = CMapMappings::identity();
        // An odd last byte reads 0xFF after it.
        assert_eq!(identity.codes(&[0, 1, 0, 2, 0]), vec![1, 2, 0xFF]);
        let mixed = CMapMappings {
            codespaces: vec![(vec![0], vec![0x80]), (vec![0x81, 0x40], vec![0x9F, 0xFC])],
            ..CMapMappings::default()
        };
        // 0xA0 starts no codespace: code 0.
        assert_eq!(
            mixed.codes(&[0x41, 0x81, 0x40, 0xA0, 0x42]),
            vec![0x41, 0x8140, 0, 0x42]
        );
        // Without codespaces every five bytes are code 0.
        assert_eq!(CMapMappings::default().codes(&[1; 6]), vec![0, 0]);
    }

    #[test]
    fn cid_truetype_glyphs_go_through_the_cmap_and_cid_to_gid_map() {
        let (parent, mut child) = type0(
            FontEncoding::Name(b"Identity-H".to_vec()),
            "CIDFontType2",
            sfnt(Vec::new()),
        );
        let c = composite(&parent, &child);
        let one = c.glyph(1, 0);
        assert_eq!(
            (
                one.present,
                one.width_program,
                one.width_dictionary,
                one.name
            ),
            (Some(true), Some(Width(500.0)), Some(Width(500.0)), None)
        );
        // W does not list CID 2: DW, else 1000.
        let two = c.glyph(2, 0);
        assert_eq!(
            (two.width_program, two.width_dictionary),
            (Some(Width(600.0)), Some(Width(1000.0)))
        );
        // GID 5 is past the program's glyphs.
        let five = c.glyph(5, 0);
        assert_eq!(
            (five.present, five.name.as_deref()),
            (Some(false), Some(NOTDEF))
        );
        // Code 0 counts as present, but is named .notdef.
        let zero = c.glyph(0, 0);
        assert_eq!(
            (zero.present, zero.name.as_deref()),
            (Some(true), Some(NOTDEF))
        );
        child.cid_to_gid_map = CidToGidMap::Stream(vec![0, 2]);
        let c = composite(&parent, &child);
        assert_eq!(c.glyph(1, 0).width_program, Some(Width(600.0)));
        assert_eq!(c.glyph(2, 0).present, Some(false));
    }

    #[test]
    fn cid_cff_glyphs_go_through_the_charset() {
        let (parent, child) = type0(
            FontEncoding::Name(b"Identity-H".to_vec()),
            "CIDFontType0",
            FontProgram::Cff(CffFacts {
                glyphs: 2,
                charset: CffCharset::Cids(vec![(0, 0), (5, 1)]),
                encoding: None,
                widths: Some(vec![Width(100.0), Width(250.0)]),
            }),
        );
        let c = composite(&parent, &child);
        let five = c.glyph(5, 0);
        assert_eq!(
            (five.present, five.width_program),
            (Some(true), Some(Width(250.0)))
        );
        // CID 6 is not in the charset: the program width is DW (1000).
        let six = c.glyph(6, 0);
        assert_eq!(
            (six.present, six.width_program),
            (Some(false), Some(Width(1000.0)))
        );
    }

    #[test]
    fn unsupported_fonts_leave_the_facts_incomplete() {
        let (parent, child) = type0(
            FontEncoding::Name(b"UniJIS-UCS2-H".to_vec()),
            "CIDFontType2",
            FontProgram::None,
        );
        let all = HashMap::from([(&parent.key, &parent), (&child.key, &child)]);
        assert!(Composite::new(&parent, &all).is_err());
        let type1 = font(
            "Type1",
            FontEncoding::Absent,
            Some(FontProgram::Cff(CffFacts {
                glyphs: 1,
                charset: CffCharset::Cids(vec![(0, 0)]),
                encoding: None,
                widths: None,
            })),
        );
        assert!(SimpleFont::new(&type1).is_err());
    }
}
