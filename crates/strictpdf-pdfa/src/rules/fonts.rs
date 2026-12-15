//! ISO 19005-3 §6.2.11.2 to §6.2.11.6: font dictionaries and programs.
//!
//! The rules read the font facts: every font of a reachable resource
//! dictionary and each Type 0 font's descendant CIDFont, with the program
//! its kind reads. Rules on rendering modes and glyphs come with the text
//! facts.

use std::collections::{BTreeSet, HashMap, HashSet};

use strictpdf_core::{Completeness, IncompleteReason};

use strictpdf_verification::{
    CMapProgram, CffCharset, CffFacts, CidSet, CidToGidMap, Differences, EvidenceRequest,
    EvidenceSet, FactKind, FontEncoding, FontFact, FontFileKey, FontKey, FontProgram, FontRole,
    GlyphFact, NameEntry, ReferencedCMap, SfntFacts, in_adobe_glyph_list,
};

use super::{each, only_if};
use crate::{RuleOutcome, Violation};

const FONTS: EvidenceRequest = EvidenceRequest::of(FactKind::Fonts);

/// The standard 14 font names (ISO 32000-1 §9.6.2.2).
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

/// The predefined CMaps ISO 32000-1 Table 118 lists, as the profile does.
const PREDEFINED_CMAPS: &[&[u8]] = &[
    b"Identity-H",
    b"Identity-V",
    b"GB-EUC-H",
    b"GB-EUC-V",
    b"GBpc-EUC-H",
    b"GBpc-EUC-V",
    b"GBK-EUC-H",
    b"GBK-EUC-V",
    b"GBKp-EUC-H",
    b"GBKp-EUC-V",
    b"GBK2K-H",
    b"GBK2K-V",
    b"UniGB-UCS2-H",
    b"UniGB-UCS2-V",
    b"UniGB-UTF16-H",
    b"UniGB-UTF16-V",
    b"B5pc-H",
    b"B5pc-V",
    b"HKscs-B5-H",
    b"HKscs-B5-V",
    b"ETen-B5-H",
    b"ETen-B5-V",
    b"ETenms-B5-H",
    b"ETenms-B5-V",
    b"CNS-EUC-H",
    b"CNS-EUC-V",
    b"UniCNS-UCS2-H",
    b"UniCNS-UCS2-V",
    b"UniCNS-UTF16-H",
    b"UniCNS-UTF16-V",
    b"83pv-RKSJ-H",
    b"90ms-RKSJ-H",
    b"90ms-RKSJ-V",
    b"90msp-RKSJ-H",
    b"90msp-RKSJ-V",
    b"90pv-RKSJ-H",
    b"Add-RKSJ-H",
    b"Add-RKSJ-V",
    b"EUC-H",
    b"EUC-V",
    b"Ext-RKSJ-H",
    b"Ext-RKSJ-V",
    b"H",
    b"V",
    b"UniJIS-UCS2-H",
    b"UniJIS-UCS2-V",
    b"UniJIS-UCS2-HW-H",
    b"UniJIS-UCS2-HW-V",
    b"UniJIS-UTF16-H",
    b"UniJIS-UTF16-V",
    b"KSC-EUC-H",
    b"KSC-EUC-V",
    b"KSCms-UHC-H",
    b"KSCms-UHC-V",
    b"KSCms-UHC-HW-H",
    b"KSCms-UHC-HW-V",
    b"KSCpc-EUC-H",
    b"UniKS-UCS2-H",
    b"UniKS-UCS2-V",
    b"UniKS-UTF16-H",
    b"UniKS-UTF16-V",
];

/// Ordering and supplement of the predefined CMaps for ISO 32000-1, as
/// veraPDF's `CharacterCollections` gives them (Registry is Adobe).
const PREDEFINED_CMAP_SYSTEMS: &[(&[u8], &[u8], i64)] = &[
    (b"GB-EUC-H", b"GB1", 0),
    (b"GB-EUC-V", b"GB1", 0),
    (b"GBpc-EUC-H", b"GB1", 0),
    (b"GBpc-EUC-V", b"GB1", 0),
    (b"GBK-EUC-H", b"GB1", 2),
    (b"GBK-EUC-V", b"GB1", 2),
    (b"GBKp-EUC-H", b"GB1", 2),
    (b"GBKp-EUC-V", b"GB1", 2),
    (b"GBK2K-H", b"GB1", 4),
    (b"GBK2K-V", b"GB1", 4),
    (b"UniGB-UCS2-H", b"GB1", 4),
    (b"UniGB-UCS2-V", b"GB1", 4),
    (b"UniGB-UTF16-H", b"GB1", 4),
    (b"UniGB-UTF16-V", b"GB1", 4),
    (b"B5pc-H", b"CNS1", 0),
    (b"B5pc-V", b"CNS1", 0),
    (b"HKscs-B5-H", b"CNS1", 3),
    (b"HKscs-B5-V", b"CNS1", 3),
    (b"ETen-B5-H", b"CNS1", 0),
    (b"ETen-B5-V", b"CNS1", 0),
    (b"ETenms-B5-H", b"CNS1", 0),
    (b"ETenms-B5-V", b"CNS1", 0),
    (b"CNS-EUC-H", b"CNS1", 0),
    (b"CNS-EUC-V", b"CNS1", 0),
    (b"UniCNS-UCS2-H", b"CNS1", 3),
    (b"UniCNS-UCS2-V", b"CNS1", 3),
    (b"UniCNS-UTF16-H", b"CNS1", 4),
    (b"UniCNS-UTF16-V", b"CNS1", 4),
    (b"83pv-RKSJ-H", b"Japan1", 1),
    (b"90ms-RKSJ-H", b"Japan1", 2),
    (b"90ms-RKSJ-V", b"Japan1", 2),
    (b"90msp-RKSJ-H", b"Japan1", 2),
    (b"90msp-RKSJ-V", b"Japan1", 2),
    (b"90pv-RKSJ-H", b"Japan1", 1),
    (b"Add-RKSJ-H", b"Japan1", 1),
    (b"Add-RKSJ-V", b"Japan1", 1),
    (b"EUC-H", b"Japan1", 1),
    (b"EUC-V", b"Japan1", 1),
    (b"Ext-RKSJ-H", b"Japan1", 2),
    (b"Ext-RKSJ-V", b"Japan1", 2),
    (b"H", b"Japan1", 1),
    (b"V", b"Japan1", 1),
    (b"UniJIS-UCS2-H", b"Japan1", 4),
    (b"UniJIS-UCS2-V", b"Japan1", 4),
    (b"UniJIS-UCS2-HW-H", b"Japan1", 4),
    (b"UniJIS-UCS2-HW-V", b"Japan1", 4),
    (b"UniJIS-UTF16-H", b"Japan1", 5),
    (b"UniJIS-UTF16-V", b"Japan1", 5),
    (b"KSC-EUC-H", b"Korea1", 0),
    (b"KSC-EUC-V", b"Korea1", 0),
    (b"KSCms-UHC-H", b"Korea1", 1),
    (b"KSCms-UHC-V", b"Korea1", 1),
    (b"KSCms-UHC-HW-H", b"Korea1", 1),
    (b"KSCms-UHC-HW-V", b"Korea1", 1),
    (b"KSCpc-EUC-H", b"Korea1", 0),
    (b"UniKS-UCS2-H", b"Korea1", 1),
    (b"UniKS-UCS2-V", b"Korea1", 1),
    (b"UniKS-UTF16-H", b"Korea1", 2),
    (b"UniKS-UTF16-V", b"Korea1", 2),
    (b"Identity-H", b"Identity", 0),
    (b"Identity-V", b"Identity", 0),
];

pub(super) fn label(font: &FontFact) -> String {
    let kind = match font.role {
        FontRole::Descendant => "descendant font",
        _ => "font",
    };
    let name = match &font.base_font {
        NameEntry::Name(name) => format!(" /{}", String::from_utf8_lossy(name)),
        _ => String::new(),
    };
    match font.object {
        Some(o) => format!("{kind} {} {}{name}", o.num, o.generation),
        None => format!("a direct {kind}{name}"),
    }
}

fn subtype_is(font: &FontFact, names: &[&[u8]]) -> bool {
    names.iter().any(|n| font.subtype.is(n))
}

/// veraPDF's simple font objects: Type 1, multiple master, TrueType and
/// Type 3 fonts.
fn is_simple(font: &FontFact) -> bool {
    font.role == FontRole::Resource
        && subtype_is(font, &[b"Type1", b"MMType1", b"TrueType", b"Type3"])
}

/// A standard 14 Type 1 font without an embedded program (veraPDF's
/// `isStandard`).
fn is_standard(font: &FontFact) -> bool {
    let embedded = font
        .descriptor
        .as_ref()
        .and_then(|d| d.font_file.as_ref())
        .is_some_and(|f| matches!(f.key, FontFileKey::FontFile | FontFileKey::FontFile3));
    subtype_is(font, &[b"Type1", b"MMType1"])
        && !embedded
        && STANDARD_14.iter().any(|n| font.base_font.is(n))
}

/// `check` on every font for which `subject` holds; not applicable
/// without one.
pub(super) fn on_fonts(
    evidence: &EvidenceSet,
    subject: fn(&FontFact) -> bool,
    check: impl Fn(&FontFact) -> Option<String>,
) -> RuleOutcome {
    let facts = evidence.fonts.as_ref();
    let outcome = each(facts, |f| {
        if !subject(f) {
            return None;
        }
        check(f).map(|problem| format!("{}: {problem}", label(f)))
    });
    only_if(facts, subject, outcome)
}

fn any_font(_: &FontFact) -> bool {
    true
}

fn simple_not_standard(font: &FontFact) -> bool {
    is_simple(font) && !is_standard(font)
}

fn type0(font: &FontFact) -> bool {
    font.role == FontRole::Resource && font.subtype.is(b"Type0")
}

/// A Type 0 font with an embedded CMap stream.
fn embedded_cmap(font: &FontFact) -> bool {
    type0(font) && matches!(font.encoding, FontEncoding::Stream { .. })
}

fn true_type(font: &FontFact) -> bool {
    font.role == FontRole::Resource && font.subtype.is(b"TrueType")
}

/// The program the font's kind reads.
fn program(font: &FontFact) -> Option<&FontProgram> {
    Some(&font.descriptor.as_ref()?.program)
}

/// veraPDF's `containsFontFile`: a program was read and parsed. A
/// CIDFontType2 program is not read when its CIDToGIDMap stream cannot be
/// decoded.
fn contains_font_file(font: &FontFact) -> Option<bool> {
    if font.subtype.is(b"CIDFontType2") && font.cid_to_gid_map == CidToGidMap::Undecodable {
        return Some(false);
    }
    program(font).map_or(Some(false), FontProgram::parsed)
}

/// A simple TrueType font's program, when read and well formed (veraPDF's
/// TrueTypeFontProgram objects).
fn true_type_program(font: &FontFact) -> Option<&SfntFacts> {
    match program(font)? {
        FontProgram::TrueType(sfnt) if true_type(font) => Some(sfnt),
        _ => None,
    }
}

fn has_true_type_program(font: &FontFact) -> bool {
    true_type_program(font).is_some()
}

fn symbolic(font: &FontFact) -> bool {
    font.descriptor.as_ref().is_some_and(|d| d.symbolic())
}

/// A descendant CIDFontType2 font (veraPDF's PDCIDFont objects).
fn cid_font_type2(font: &FontFact) -> bool {
    font.role == FontRole::Descendant && font.subtype.is(b"CIDFontType2")
}

rule!(
    /// R-6.2.11.2-1: `/Type` is `/Font`.
    FontType,
    "R-6.2.11.2-1",
    "6.2.11.2",
    "A font dictionary has Type Font.",
    FONTS,
    |evidence| on_fonts(evidence, any_font, |f| (!f.type_entry.is(b"Font"))
        .then(|| "Type is not /Font".to_owned()))
);

rule!(
    /// R-6.2.11.2-2: a known font subtype.
    FontSubtype,
    "R-6.2.11.2-2",
    "6.2.11.2",
    "A font's Subtype is Type1, MMType1, TrueType, Type3, Type0, CIDFontType0 or CIDFontType2.",
    FONTS,
    |evidence| on_fonts(evidence, any_font, |f| {
        let known = subtype_is(
            f,
            &[
                b"Type1",
                b"MMType1",
                b"TrueType",
                b"Type3",
                b"Type0",
                b"CIDFontType0",
                b"CIDFontType2",
            ],
        );
        (!known).then(|| match &f.subtype {
            NameEntry::Name(name) => format!("Subtype /{}", String::from_utf8_lossy(name)),
            _ => "no Subtype name".to_owned(),
        })
    })
);

rule!(
    /// R-6.2.11.2-3: every font but Type 3 has a `/BaseFont` name.
    FontBaseFont,
    "R-6.2.11.2-3",
    "6.2.11.2",
    "A font other than Type 3 has a BaseFont name.",
    FONTS,
    |evidence| on_fonts(evidence, any_font, |f| {
        let named = f.subtype.is(b"Type3") || matches!(f.base_font, NameEntry::Name(_));
        (!named).then(|| "no BaseFont name".to_owned())
    })
);

rule!(
    /// R-6.2.11.2-4: a simple font that is not standard has `/FirstChar`.
    FontFirstChar,
    "R-6.2.11.2-4",
    "6.2.11.2",
    "A simple font other than an unembedded standard 14 font has FirstChar.",
    FONTS,
    |evidence| on_fonts(evidence, simple_not_standard, |f| f
        .first_char
        .is_none()
        .then(|| "no FirstChar".to_owned()))
);

rule!(
    /// R-6.2.11.2-5: a simple font that is not standard has `/LastChar`.
    FontLastChar,
    "R-6.2.11.2-5",
    "6.2.11.2",
    "A simple font other than an unembedded standard 14 font has LastChar.",
    FONTS,
    |evidence| on_fonts(evidence, simple_not_standard, |f| f
        .last_char
        .is_none()
        .then(|| "no LastChar".to_owned()))
);

rule!(
    /// R-6.2.11.2-6: `/Widths` has LastChar − FirstChar + 1 entries.
    FontWidths,
    "R-6.2.11.2-6",
    "6.2.11.2",
    "A simple font other than an unembedded standard 14 font has a Widths array of LastChar - FirstChar + 1 entries.",
    FONTS,
    |evidence| on_fonts(evidence, simple_not_standard, |f| {
        let Some(size) = f.widths.as_ref().map(Vec::len) else {
            return Some("no Widths array".to_owned());
        };
        let expected = match (f.first_char, f.last_char) {
            (Some(first), Some(last)) => last.checked_sub(first).and_then(|d| d.checked_add(1)),
            _ => None,
        };
        let matches = i64::try_from(size)
            .ok()
            .zip(expected)
            .is_some_and(|(s, e)| s == e);
        (!matches).then(|| match expected {
            Some(expected) => format!("Widths has {size} entries, not {expected}"),
            None => format!("Widths has {size} entries but FirstChar or LastChar is missing"),
        })
    })
);

rule!(
    /// R-6.2.11.2-7: an embedded program's `/Subtype` is allowed.
    FontFileSubtype,
    "R-6.2.11.2-7",
    "6.2.11.2",
    "An embedded font program's Subtype, if any, is Type1C, CIDFontType0C or OpenType.",
    FONTS,
    |evidence| on_fonts(evidence, any_font, |f| {
        let file = f.descriptor.as_ref()?.font_file.as_ref()?;
        let NameEntry::Name(subtype) = &file.subtype else {
            return None;
        };
        (!matches!(
            subtype.as_slice(),
            b"Type1C" | b"CIDFontType0C" | b"OpenType"
        ))
        .then(|| {
            format!(
                "font program {} {} has Subtype /{}",
                file.object.num,
                file.object.generation,
                String::from_utf8_lossy(subtype)
            )
        })
    })
);

rule!(
    /// R-6.2.11.3.3-1: a Type 0 CMap is predefined or embedded.
    Type0CMap,
    "R-6.2.11.3.3-1",
    "6.2.11.3.3",
    "A Type 0 font's CMap is one of the predefined CMaps or is embedded.",
    FONTS,
    |evidence| on_fonts(evidence, type0, |f| match &f.encoding {
        // veraPDF has no CMap object without an Encoding.
        FontEncoding::Absent | FontEncoding::Stream { .. } => None,
        FontEncoding::Name(name) => (!PREDEFINED_CMAPS.contains(&name.as_slice()))
            .then(|| format!("CMap /{} is not predefined", String::from_utf8_lossy(name))),
        _ => Some("Encoding is neither a CMap name nor a CMap stream".to_owned()),
    })
);

rule!(
    /// R-6.2.11.6-2: a non-symbolic TrueType font uses MacRomanEncoding or
    /// WinAnsiEncoding, and Differences only with Adobe Glyph List names
    /// and, for an embedded program, a (3,1) cmap subtable.
    NonSymbolicTrueTypeEncoding,
    "R-6.2.11.6-2",
    "6.2.11.6",
    "A non-symbolic TrueType font has MacRomanEncoding or WinAnsiEncoding, and Differences only with Adobe Glyph List names and a (3,1) cmap.",
    FONTS,
    |evidence| on_fonts(evidence, true_type, |f| {
        if symbolic(f) {
            return None;
        }
        let encoding = simple_encoding(&f.encoding);
        if !matches!(encoding, Some(b"MacRomanEncoding" | b"WinAnsiEncoding")) {
            return Some(match encoding {
                Some(name) => format!(
                    "non-symbolic, with Encoding /{}",
                    String::from_utf8_lossy(name)
                ),
                None => "non-symbolic, without an Encoding name".to_owned(),
            });
        }
        let FontEncoding::Dictionary { differences, .. } = &f.encoding else {
            return None;
        };
        if !differences.present() {
            return None;
        }
        differences_problem(f, differences)
    })
);

/// veraPDF's `Encoding` of a simple font: a name, or an encoding
/// dictionary's BaseEncoding name.
fn simple_encoding(encoding: &FontEncoding) -> Option<&[u8]> {
    match encoding {
        FontEncoding::Name(name) => Some(name),
        FontEncoding::Dictionary {
            base_encoding: NameEntry::Name(name),
            ..
        } => Some(name),
        _ => None,
    }
}

/// Why Differences are not Unicode compliant (veraPDF's
/// `differencesAreUnicodeCompliant`): with no embedded program they are;
/// otherwise the program must parse, have a (3,1) cmap subtable, and
/// every name must be in the Adobe Glyph List.
fn differences_problem(font: &FontFact, differences: &Differences) -> Option<String> {
    match program(font) {
        None | Some(FontProgram::None | FontProgram::Unread) => return None,
        Some(FontProgram::TrueType(sfnt)) => {
            if !sfnt.has_cmap(3, 1) {
                return Some(
                    "non-symbolic, with Differences and no (3,1) cmap subtable".to_owned(),
                );
            }
        }
        Some(FontProgram::Cff(_)) => {
            return Some(
                "non-symbolic, with Differences and a CFF program without a (3,1) cmap subtable"
                    .to_owned(),
            );
        }
        Some(_) => {
            return Some(
                "non-symbolic, with Differences and a font program that cannot be read".to_owned(),
            );
        }
    }
    let unlisted: Vec<String> = differences
        .names()
        .filter(|name| !in_adobe_glyph_list(name))
        .map(|name| format!("/{}", String::from_utf8_lossy(name)))
        .collect();
    (!unlisted.is_empty()).then(|| {
        format!(
            "non-symbolic, with Differences names not in the Adobe Glyph List: {}",
            unlisted.join(" ")
        )
    })
}

rule!(
    /// R-6.2.11.6-3: a symbolic TrueType font has no encoding.
    SymbolicTrueTypeEncoding,
    "R-6.2.11.6-3",
    "6.2.11.6",
    "A symbolic TrueType font has no Encoding entry.",
    FONTS,
    |evidence| on_fonts(evidence, true_type, |f| {
        if !f.descriptor.as_ref().is_some_and(|d| d.symbolic()) {
            return None;
        }
        simple_encoding(&f.encoding)
            .map(|name| format!("symbolic, with Encoding /{}", String::from_utf8_lossy(name)))
    })
);

/// The CMap name, registry, ordering and supplement veraPDF reads for a
/// Type 0 font's Encoding.
struct CmapSystem<'f> {
    name: &'f [u8],
    registry: Option<&'f [u8]>,
    ordering: Option<&'f [u8]>,
    supplement: i64,
}

fn cmap_system(encoding: &FontEncoding) -> CmapSystem<'_> {
    let system = |name, registry, ordering, supplement| CmapSystem {
        name,
        registry,
        ordering,
        supplement,
    };
    match encoding {
        FontEncoding::Name(name) => {
            match PREDEFINED_CMAP_SYSTEMS
                .iter()
                .find(|(n, _, _)| *n == name.as_slice())
            {
                Some((_, ordering, supplement)) => system(
                    name,
                    Some(b"Adobe".as_slice()),
                    Some(*ordering),
                    *supplement,
                ),
                None => system(name, None, None, 0),
            }
        }
        FontEncoding::Stream {
            cmap_name,
            cid_system_info,
            ..
        } => {
            let name = match cmap_name {
                NameEntry::Name(name) => name.as_slice(),
                _ => b"",
            };
            match cid_system_info {
                Some(info) => system(
                    name,
                    info.registry.as_deref(),
                    info.ordering.as_deref(),
                    info.supplement.unwrap_or(0),
                ),
                None => system(name, None, None, 0),
            }
        }
        _ => system(b"", None, None, 0),
    }
}

rule!(
    /// R-6.2.11.3.1-1: the CMap and the CIDFont use compatible character
    /// collections. ISO 19005-3 §6.2.11.3.1 wants the CIDFont's
    /// Supplement greater than or equal to the CMap's, so that the font
    /// has a glyph for every CID the CMap can give; the veraPDF profile
    /// tests the opposite (`CIDFontSupplement <= CMapSupplement`).
    Type0CharacterCollection,
    "R-6.2.11.3.1-1",
    "6.2.11.3.1",
    "A Type 0 font's CMap is Identity-H or Identity-V, or has the CIDFont's Registry and Ordering and a Supplement no greater than the CIDFont's.",
    FONTS,
    |evidence| on_fonts(evidence, type0, |f| {
        let CmapSystem {
            name,
            registry,
            ordering,
            supplement,
        } = cmap_system(&f.encoding);
        if matches!(name, b"Identity-H" | b"Identity-V") {
            return None;
        }
        let font = f.cid_system_info.as_ref();
        let font_registry = font.and_then(|i| i.registry.as_deref());
        let font_ordering = font.and_then(|i| i.ordering.as_deref());
        let font_supplement = font.and_then(|i| i.supplement).unwrap_or(0);
        let text = |v: Option<&[u8]>| {
            v.map_or_else(
                || "none".to_owned(),
                |v| String::from_utf8_lossy(v).into_owned(),
            )
        };
        let compatible = font_ordering.is_some()
            && font_ordering == ordering
            && font_registry.is_some()
            && font_registry == registry
            && font_supplement >= supplement;
        (!compatible).then(|| {
            format!(
                "the CIDFont's {}-{}-{font_supplement} does not cover CMap {}-{}-{supplement}",
                text(font_registry),
                text(font_ordering),
                text(registry),
                text(ordering)
            )
        })
    })
);

rule!(
    /// R-6.2.11.3.3-2: an embedded CMap's program and dictionary agree on
    /// the writing mode.
    CMapWMode,
    "R-6.2.11.3.3-2",
    "6.2.11.3.3",
    "An embedded CMap's WMode in the program equals the WMode of its stream dictionary.",
    FONTS,
    |evidence| on_fonts(evidence, embedded_cmap, |f| {
        let FontEncoding::Stream {
            dict_wmode,
            program,
            ..
        } = &f.encoding
        else {
            return None;
        };
        match program {
            CMapProgram::Read { wmode, .. } => {
                let (program, dictionary) = (wmode.unwrap_or(0), dict_wmode.unwrap_or(0));
                (program != dictionary).then(|| {
                    format!("CMap program WMode {program}, stream dictionary WMode {dictionary}")
                })
            }
            CMapProgram::Invalid => Some("the CMap data cannot be decoded".to_owned()),
            // Unread data leaves the font facts incomplete.
            _ => None,
        }
    })
);

rule!(
    /// R-6.2.11.3.3-3: a CMap references only predefined CMaps.
    CMapReferences,
    "R-6.2.11.3.3-3",
    "6.2.11.3.3",
    "An embedded CMap references (UseCMap, usecmap) only predefined CMaps.",
    FONTS,
    |evidence| on_fonts(evidence, embedded_cmap, |f| {
        let FontEncoding::Stream {
            use_cmap, program, ..
        } = &f.encoding
        else {
            return None;
        };
        let mut referenced: Vec<&[u8]> = match use_cmap {
            ReferencedCMap::Name(name) => vec![name],
            ReferencedCMap::Stream {
                cmap_name: NameEntry::Name(name),
                ..
            } => vec![name],
            ReferencedCMap::Stream { .. } | ReferencedCMap::Malformed => vec![b""],
            _ => vec![],
        };
        if let CMapProgram::Read { usecmap, .. } = program {
            referenced.extend(usecmap.iter().map(Vec::as_slice));
        }
        let mut other: Vec<String> = Vec::new();
        for name in referenced {
            let name = format!("/{}", String::from_utf8_lossy(name));
            if !PREDEFINED_CMAPS.contains(&&name.as_bytes()[1..]) && !other.contains(&name) {
                other.push(name);
            }
        }
        (!other.is_empty()).then(|| format!("references CMaps {}", other.join(", ")))
    })
);

rule!(
    /// R-6.2.11.3.2-1: an embedded CIDFontType2 font has a CIDToGIDMap
    /// stream or `/Identity`.
    CidFontType2CidToGidMap,
    "R-6.2.11.3.2-1",
    "6.2.11.3.2",
    "An embedded Type 2 CIDFont has a CIDToGIDMap stream or /Identity.",
    FONTS,
    |evidence| on_fonts(evidence, cid_font_type2, |f| {
        let missing = matches!(
            f.cid_to_gid_map,
            CidToGidMap::Absent | CidToGidMap::Malformed
        );
        if !missing || contains_font_file(f) != Some(true) {
            return None;
        }
        Some(match f.cid_to_gid_map {
            CidToGidMap::Absent => "embedded, without CIDToGIDMap".to_owned(),
            _ => "embedded, with a CIDToGIDMap that is neither a stream nor /Identity".to_owned(),
        })
    })
);

pub(super) const GLYPHS: EvidenceRequest = EvidenceRequest::of(FactKind::Glyphs);

/// The glyph, by font dictionary and code.
pub(super) fn glyph_label(glyph: &GlyphFact) -> String {
    let font = match &glyph.font {
        FontKey::Object(o) => format!("font {} {}", o.num, o.generation),
        FontKey::Direct { container, .. } => {
            format!(
                "a direct font in {} {}",
                container.num, container.generation
            )
        }
    };
    format!("{font}, code {}", glyph.code)
}

fn on_glyphs(evidence: &EvidenceSet, check: impl Fn(&GlyphFact) -> Option<String>) -> RuleOutcome {
    each(evidence.glyphs.as_ref(), |g| {
        check(g).map(|problem| format!("{}: {problem}", glyph_label(g)))
    })
}

rule!(
    /// R-6.2.11.4.1-2: a glyph shown other than in rendering mode 3 is in
    /// the font program.
    GlyphsPresent,
    "R-6.2.11.4.1-2",
    "6.2.11.4.1",
    "Every glyph used for text other than in rendering mode 3 is in the embedded font program.",
    GLYPHS,
    |evidence| on_glyphs(evidence, |g| (g.rendering_mode != 3
        && g.present == Some(false))
    .then(|| format!(
        "not in the font program (rendering mode {})",
        g.rendering_mode
    )))
);

rule!(
    /// R-6.2.11.5-1: the dictionary and program widths of a glyph shown
    /// other than in rendering mode 3 differ by at most 1/1000 em.
    GlyphWidths,
    "R-6.2.11.5-1",
    "6.2.11.5",
    "The font dictionary and the font program agree on the width of every glyph used for text other than in rendering mode 3.",
    GLYPHS,
    |evidence| on_glyphs(evidence, |g| {
        if g.rendering_mode == 3 {
            return None;
        }
        let (Some(dictionary), Some(program)) = (g.width_dictionary, g.width_program) else {
            return None;
        };
        ((program.0 - dictionary.0).abs() > 1.0).then(|| {
            format!(
                "width {} in the font dictionary, {} in the font program",
                dictionary.0, program.0
            )
        })
    })
);

rule!(
    /// R-6.2.11.8-1: no shown glyph is `.notdef`.
    NoNotdefGlyphs,
    "R-6.2.11.8-1",
    "6.2.11.8",
    "No text uses the .notdef glyph.",
    GLYPHS,
    |evidence| on_glyphs(evidence, |g| (g.name.as_deref()
        == Some(b".notdef".as_slice()))
    .then(|| format!("the .notdef glyph (rendering mode {})", g.rendering_mode)))
);

const FONTS_AND_TEXT: EvidenceRequest =
    EvidenceRequest::of(FactKind::Fonts).with(FactKind::TextShows);

rule!(
    /// R-6.2.11.4.1-1: a font used for visible text, other than Type 3 and
    /// Type 0, embeds a program that parses (the descendant of a Type 0
    /// font included).
    FontsEmbedded,
    "R-6.2.11.4.1-1",
    "6.2.11.4.1",
    "A font used for text other than in rendering mode 3 embeds its program.",
    FONTS_AND_TEXT,
    |evidence| embedded(evidence)
);

fn embedded(evidence: &EvidenceSet) -> RuleOutcome {
    let (Some(fonts), Some(shows)) = (evidence.fonts.as_ref(), evidence.text_shows.as_ref()) else {
        return RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
            feature: "evidence was not collected",
        });
    };
    let by_key: HashMap<&FontKey, &FontFact> = fonts
        .observations
        .iter()
        .map(|o| (&o.fact.key, &o.fact))
        .collect();
    let mut violations = Vec::new();
    let mut undecided = false;
    let mut reported = HashSet::new();
    for show in &shows.observations {
        if show.fact.rendering_mode == 3 {
            continue;
        }
        let Some(font) = by_key.get(&show.fact.font) else {
            continue;
        };
        let mut used = vec![*font];
        if font.subtype.is(b"Type0")
            && let Some(descendant) = font.descendant.as_ref().and_then(|d| by_key.get(d))
        {
            used.push(descendant);
        }
        for font in used {
            if subtype_is(font, &[b"Type3", b"Type0"]) {
                continue;
            }
            match contains_font_file(font) {
                Some(true) => {}
                Some(false) => {
                    if reported.insert(&font.key) {
                        violations.push(Violation::new(
                            format!(
                                "{}: used for text in rendering mode {} without an embedded program{}",
                                label(font),
                                show.fact.rendering_mode,
                                match program(font) {
                                    Some(FontProgram::Malformed(problem)) => {
                                        format!(" (the program does not read: {problem})")
                                    }
                                    Some(FontProgram::Undecodable) => {
                                        " (the program cannot be decoded)".to_owned()
                                    }
                                    _ => String::new(),
                                }
                            ),
                            show.provenance,
                        ));
                    }
                }
                None => undecided = true,
            }
        }
    }
    if !violations.is_empty() {
        return RuleOutcome::Failed(violations);
    }
    for completeness in [&fonts.completeness, &shows.completeness] {
        if let Completeness::Incomplete(reason) = completeness {
            return RuleOutcome::Indeterminate(reason.clone());
        }
    }
    if undecided {
        return RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
            feature: "an unread font program",
        });
    }
    if shows
        .observations
        .iter()
        .all(|s| s.fact.rendering_mode == 3)
        || shows.observations.is_empty()
    {
        return RuleOutcome::NotApplicable;
    }
    RuleOutcome::Passed
}

/// A Type 1 font (veraPDF's PDType1Font objects).
fn type1(font: &FontFact) -> bool {
    font.role == FontRole::Resource && subtype_is(font, &[b"Type1", b"MMType1"])
}

/// A descendant CIDFont (veraPDF's PDCIDFont objects).
fn cid_font(font: &FontFact) -> bool {
    font.role == FontRole::Descendant && subtype_is(font, &[b"CIDFontType0", b"CIDFontType2"])
}

rule!(
    /// R-6.2.11.4.2-1: an embedded Type 1 font's CharSet lists exactly
    /// the program's glyphs. ISO 19005-3 §6.2.11.4.2 applies to every
    /// embedded Type 1 font with a CharSet; the veraPDF profile only to
    /// subsets (BaseFont with an `ABCDEF+` tag).
    Type1CharSet,
    "R-6.2.11.4.2-1",
    "6.2.11.4.2",
    "The CharSet of an embedded Type 1 font lists all glyphs of its program.",
    FONTS,
    |evidence| on_fonts(evidence, type1, |f| {
        let descriptor = f.descriptor.as_ref()?;
        let listed = descriptor.char_set.as_ref()?;
        if contains_font_file(f) != Some(true) {
            return None;
        }
        let program: &[Vec<u8>] = match &descriptor.program {
            FontProgram::Type1(t) => &t.glyphs,
            FontProgram::Cff(CffFacts {
                charset: CffCharset::Names(names),
                ..
            }) => names,
            _ => &[],
        };
        char_set_problem(listed, program)
    })
);

/// veraPDF's `charSetListsAllGlyphs` (PDF/A-2 and later): the CharSet has
/// as many names as the program, or one fewer, and both list the same
/// glyphs apart from `.notdef`.
fn char_set_problem(listed: &[Vec<u8>], program: &[Vec<u8>]) -> Option<String> {
    let listed: BTreeSet<&[u8]> = listed.iter().map(Vec::as_slice).collect();
    let program: BTreeSet<&[u8]> = program.iter().map(Vec::as_slice).collect();
    let show = |name: &[u8]| format!("/{}", String::from_utf8_lossy(name));
    if listed.len() != program.len() && listed.len() + 1 != program.len() {
        return Some(format!(
            "CharSet lists {} glyphs, the program has {}",
            listed.len(),
            program.len()
        ));
    }
    let notdef: &[u8] = b".notdef";
    if let Some(name) = listed
        .iter()
        .find(|n| **n != notdef && !program.contains(*n))
    {
        return Some(format!(
            "CharSet lists {}, which the program lacks",
            show(name)
        ));
    }
    if let Some(name) = program
        .iter()
        .find(|n| **n != notdef && !listed.contains(*n))
    {
        return Some(format!(
            "the program has {}, which CharSet does not list",
            show(name)
        ));
    }
    None
}

rule!(
    /// R-6.2.11.4.2-2: an embedded CIDFont's CIDSet lists exactly the
    /// program's CIDs. ISO 19005-3 §6.2.11.4.2 applies to every embedded
    /// CIDFont with a CIDSet; the veraPDF profile only to subsets.
    CidFontCidSet,
    "R-6.2.11.4.2-2",
    "6.2.11.4.2",
    "The CIDSet of an embedded CIDFont lists all glyphs of its program.",
    FONTS,
    |evidence| on_fonts(evidence, cid_font, |f| {
        let descriptor = f.descriptor.as_ref()?;
        if matches!(descriptor.cid_set, CidSet::Absent | CidSet::Unread)
            || contains_font_file(f) != Some(true)
        {
            return None;
        }
        let CidSet::Bytes(bits) = &descriptor.cid_set else {
            return Some("CIDSet cannot be decoded".to_owned());
        };
        cid_set_problem(f, &descriptor.program, bits)
    })
);

/// The CIDs a CIDFont's program has (veraPDF's `getCIDList`), and whether
/// it has a glyph for a CID other than 0 (`containsCID`).
fn program_cids<'f>(
    font: &'f FontFact,
    program: &'f FontProgram,
) -> (Vec<u32>, Box<dyn Fn(u32) -> bool + 'f>) {
    match program {
        FontProgram::Cff(CffFacts {
            charset: CffCharset::Cids(pairs),
            ..
        }) => (
            pairs.iter().map(|&(cid, _)| cid).collect(),
            Box::new(move |cid| {
                pairs
                    .binary_search_by_key(&cid, |&(c, _)| c)
                    .is_ok_and(|i| pairs[i].1 != 0)
            }),
        ),
        FontProgram::TrueType(sfnt) => {
            let glyphs = u32::from(sfnt.glyph_count());
            match &font.cid_to_gid_map {
                CidToGidMap::Stream(gids) => {
                    let contains = move |cid: u32| {
                        cid != 0
                            && usize::try_from(cid)
                                .ok()
                                .and_then(|i| gids.get(i))
                                .is_some_and(|&gid| u32::from(gid) < glyphs)
                    };
                    let list = (0..u32::try_from(gids.len()).unwrap_or(u32::MAX))
                        .filter(|&cid| contains(cid))
                        .collect();
                    (list, Box::new(contains))
                }
                // Identity, also by default.
                _ => (
                    (0..u32::from(sfnt.h_metrics)).collect(),
                    Box::new(move |cid| cid != 0 && cid < glyphs),
                ),
            }
        }
        _ => (Vec::new(), Box::new(|_| false)),
    }
}

/// veraPDF's `cidSetListsAllGlyphs` (PDF/A-2 and later).
fn cid_set_problem(font: &FontFact, program: &FontProgram, bits: &[u8]) -> Option<String> {
    let bit = |cid: u32| {
        usize::try_from(cid / 8)
            .ok()
            .and_then(|i| bits.get(i))
            .is_some_and(|byte| byte & (0x80 >> (cid % 8)) != 0)
    };
    let (cids, contains) = program_cids(font, program);
    if let Some(cid) = cids.iter().find(|&&cid| cid != 0 && !bit(cid)) {
        return Some(format!(
            "the program has CID {cid}, which CIDSet does not list"
        ));
    }
    let size = u32::try_from(bits.len() * 8).unwrap_or(u32::MAX);
    (1..size)
        .find(|&cid| bit(cid) && !contains(cid))
        .map(|cid| format!("CIDSet lists CID {cid}, which the program lacks"))
}

rule!(
    /// R-6.2.11.6-1: a non-symbolic TrueType program has a non-symbolic
    /// cmap subtable.
    NonSymbolicTrueTypeCmap,
    "R-6.2.11.6-1",
    "6.2.11.6",
    "A non-symbolic TrueType font program has a non-symbolic cmap subtable.",
    FONTS,
    |evidence| on_fonts(evidence, has_true_type_program, |f| {
        let sfnt = true_type_program(f)?;
        let needed = if sfnt.has_cmap(3, 0) { 2 } else { 1 };
        (!symbolic(f) && sfnt.cmaps.len() < needed).then(|| {
            format!(
                "non-symbolic, with {} cmap subtables{}",
                sfnt.cmaps.len(),
                if needed == 2 {
                    ", the only one (3,0)"
                } else {
                    ""
                }
            )
        })
    })
);

rule!(
    /// R-6.2.11.6-4: a symbolic TrueType program has exactly one cmap
    /// subtable or a (3,0) one.
    SymbolicTrueTypeCmap,
    "R-6.2.11.6-4",
    "6.2.11.6",
    "A symbolic TrueType font program has one cmap subtable or a (3,0) subtable.",
    FONTS,
    |evidence| on_fonts(evidence, has_true_type_program, |f| {
        let sfnt = true_type_program(f)?;
        (symbolic(f) && sfnt.cmaps.len() != 1 && !sfnt.has_cmap(3, 0)).then(|| {
            format!(
                "symbolic, with {} cmap subtables and none (3,0)",
                sfnt.cmaps.len()
            )
        })
    })
);

rule!(
    /// R-6.1.13-10: an embedded CMap maps to no CID above 65535.
    CMapMaximalCid,
    "R-6.1.13-10",
    "6.1.13",
    "An embedded CMap contains no CID value greater than 65535.",
    FONTS,
    |evidence| on_fonts(evidence, embedded_cmap, |f| {
        let FontEncoding::Stream { program, .. } = &f.encoding else {
            return None;
        };
        match program {
            CMapProgram::Read { max_cid, .. } if *max_cid > 65_535 => {
                Some(format!("CMap maps to CID {max_cid}"))
            }
            _ => None,
        }
    })
);
