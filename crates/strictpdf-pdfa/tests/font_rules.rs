//! Rules over font dictionaries and TrueType programs (§6.2.11.2,
//! §6.2.11.3, §6.2.11.6), on hand-made font facts.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    CMapProgram, CffCharset, CffFacts, CidSet, CidSystemInfo, CidToGidMap, ContentContext,
    Differences, DifferencesItem, EvidenceSet, Facts, FontDescriptorFact, FontEncoding, FontFact,
    FontFileFact, FontFileKey, FontKey, FontProgram, FontRole, GlyphFact, NameEntry, Observation,
    ReferencedCMap, SfntFacts, TextShowFact, Type1Facts, Width,
};

fn name(n: &str) -> NameEntry {
    NameEntry::Name(n.as_bytes().to_vec())
}

fn font(subtype: &str, base_font: &str) -> FontFact {
    FontFact {
        object: Some(ObjRef {
            num: 5,
            generation: 0,
        }),
        key: FontKey::Object(ObjRef {
            num: 5,
            generation: 0,
        }),
        descendant: None,
        role: FontRole::Resource,
        type_entry: name("Font"),
        subtype: name(subtype),
        base_font: name(base_font),
        first_char: Some(32),
        last_char: Some(34),
        widths: Some(vec![None; 3]),
        encoding: FontEncoding::Absent,
        descriptor: Some(FontDescriptorFact {
            flags: Some(32),
            font_file: Some(FontFileFact {
                key: FontFileKey::FontFile2,
                object: ObjRef {
                    num: 6,
                    generation: 0,
                },
                subtype: NameEntry::Absent,
            }),
            program: FontProgram::None,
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

fn cmap_stream(cmap_name: &str, cid_system_info: Option<CidSystemInfo>) -> FontEncoding {
    FontEncoding::Stream {
        object: ObjRef {
            num: 9,
            generation: 0,
        },
        cmap_name: name(cmap_name),
        cid_system_info,
        dict_wmode: None,
        use_cmap: ReferencedCMap::Absent,
        program: CMapProgram::Read {
            wmode: None,
            usecmap: Vec::new(),
            max_cid: 0,
            mappings: Box::default(),
        },
    }
}

fn evaluate(id: &str, fonts: Vec<FontFact>) -> RuleOutcome {
    evaluate_with(id, fonts, &[])
}

fn observed<T>(facts: Vec<T>) -> Facts<T> {
    Facts {
        observations: facts
            .into_iter()
            .map(|fact| Observation {
                fact,
                provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
            })
            .collect(),
        completeness: Completeness::Complete,
    }
}

/// Evaluates `id` with fonts and text shows (font object number,
/// rendering mode).
fn evaluate_with(id: &str, fonts: Vec<FontFact>, shows: &[(u32, i64)]) -> RuleOutcome {
    let rule: &dyn Rule = *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap();
    let mut set = EvidenceSet::default();
    set.fonts = Some(observed(fonts));
    set.text_shows = Some(observed(
        shows
            .iter()
            .map(|&(num, rendering_mode)| TextShowFact {
                context: ContentContext::Page { index: 0 },
                font: FontKey::Object(ObjRef { num, generation: 0 }),
                rendering_mode,
                strings: std::collections::BTreeSet::new(),
            })
            .collect(),
    ));
    rule.evaluate(&set)
}

fn failed(outcome: &RuleOutcome) -> bool {
    matches!(outcome, RuleOutcome::Failed(_))
}

const ALL: [&str; 10] = [
    "R-6.2.11.2-1",
    "R-6.2.11.2-2",
    "R-6.2.11.2-3",
    "R-6.2.11.2-4",
    "R-6.2.11.2-5",
    "R-6.2.11.2-6",
    "R-6.2.11.2-7",
    "R-6.2.11.3.1-1",
    "R-6.2.11.3.3-1",
    "R-6.2.11.6-3",
];

#[test]
fn well_formed_fonts_pass_and_no_fonts_is_not_applicable() {
    let mut type0 = font("Type0", "ABCDEF+Arial-Identity-H");
    type0.encoding = FontEncoding::Name(b"Identity-H".to_vec());
    type0.descriptor = None;
    let mut descendant = font("CIDFontType2", "ABCDEF+Arial");
    descendant.role = FontRole::Descendant;
    let fonts = vec![font("TrueType", "Arial"), type0, descendant];
    for id in ALL {
        assert_eq!(evaluate(id, fonts.clone()), RuleOutcome::Passed, "{id}");
        assert_eq!(evaluate(id, vec![]), RuleOutcome::NotApplicable, "{id}");
    }
}

#[test]
fn dictionary_problems_fail() {
    let mut f = font("TrueType", "Arial");
    f.type_entry = NameEntry::Absent;
    assert!(failed(&evaluate("R-6.2.11.2-1", vec![f])));
    assert!(failed(&evaluate("R-6.2.11.2-2", vec![font("Type2", "X")])));
    let mut f = font("TrueType", "Arial");
    f.base_font = NameEntry::Absent;
    assert!(failed(&evaluate("R-6.2.11.2-3", vec![f.clone()])));
    f.subtype = name("Type3");
    assert_eq!(evaluate("R-6.2.11.2-3", vec![f]), RuleOutcome::Passed);
    let mut f = font("Type1", "LuciduxSans");
    f.first_char = None;
    assert!(failed(&evaluate("R-6.2.11.2-4", vec![f.clone()])));
    assert!(failed(&evaluate("R-6.2.11.2-6", vec![f])));
    let mut f = font("TrueType", "Arial");
    f.last_char = None;
    assert!(failed(&evaluate("R-6.2.11.2-5", vec![f])));
    let mut f = font("TrueType", "Arial");
    f.widths = Some(vec![None; 2]);
    assert!(failed(&evaluate("R-6.2.11.2-6", vec![f])));
    let mut f = font("Type1", "X");
    f.descriptor.as_mut().unwrap().font_file = Some(FontFileFact {
        key: FontFileKey::FontFile3,
        object: ObjRef {
            num: 6,
            generation: 0,
        },
        subtype: name("Type1"),
    });
    assert!(failed(&evaluate("R-6.2.11.2-7", vec![f])));
}

#[test]
fn unembedded_standard_fonts_need_no_widths() {
    let mut helvetica = font("Type1", "Helvetica");
    helvetica.first_char = None;
    helvetica.last_char = None;
    helvetica.widths = None;
    helvetica.descriptor = None;
    for id in ["R-6.2.11.2-4", "R-6.2.11.2-5", "R-6.2.11.2-6"] {
        assert_eq!(
            evaluate(id, vec![helvetica.clone()]),
            RuleOutcome::NotApplicable,
            "{id}"
        );
    }
    // Embedded, it is not standard any more.
    helvetica.descriptor = font("Type1", "Helvetica").descriptor;
    helvetica
        .descriptor
        .as_mut()
        .unwrap()
        .font_file
        .as_mut()
        .unwrap()
        .key = FontFileKey::FontFile;
    assert!(failed(&evaluate("R-6.2.11.2-4", vec![helvetica])));
}

#[test]
fn cmaps_and_symbolic_truetype_encodings() {
    let mut type0 = font("Type0", "X");
    type0.encoding = FontEncoding::Name(b"Custom-H".to_vec());
    assert!(failed(&evaluate("R-6.2.11.3.3-1", vec![type0.clone()])));
    type0.encoding = cmap_stream("Custom-H", None);
    assert_eq!(evaluate("R-6.2.11.3.3-1", vec![type0]), RuleOutcome::Passed);
    let mut symbolic = font("TrueType", "Wingdings");
    symbolic.descriptor.as_mut().unwrap().flags = Some(4);
    assert_eq!(
        evaluate("R-6.2.11.6-3", vec![symbolic.clone()]),
        RuleOutcome::Passed
    );
    symbolic.encoding = FontEncoding::Name(b"WinAnsiEncoding".to_vec());
    assert!(failed(&evaluate("R-6.2.11.6-3", vec![symbolic.clone()])));
    // A dictionary without BaseEncoding reads as no encoding in veraPDF.
    symbolic.encoding = FontEncoding::Dictionary {
        base_encoding: NameEntry::Absent,
        differences: Differences::Other,
    };
    assert_eq!(
        evaluate("R-6.2.11.6-3", vec![symbolic]),
        RuleOutcome::Passed
    );
}

fn system(registry: &str, ordering: &str, supplement: i64) -> Option<CidSystemInfo> {
    Some(CidSystemInfo {
        registry: Some(registry.as_bytes().to_vec()),
        ordering: Some(ordering.as_bytes().to_vec()),
        supplement: Some(supplement),
    })
}

#[test]
fn cmap_and_cidfont_character_collections() {
    let id = "R-6.2.11.3.1-1";
    let mut type0 = font("Type0", "X");
    // UniJIS-UCS2-H is Adobe-Japan1-4 for ISO 32000-1.
    type0.encoding = FontEncoding::Name(b"UniJIS-UCS2-H".to_vec());
    type0.cid_system_info = system("Adobe", "Japan1", 4);
    assert_eq!(evaluate(id, vec![type0.clone()]), RuleOutcome::Passed);
    // ISO 19005-3 §6.2.11.3.1: the CIDFont's Supplement may be higher
    // than the CMap's, never lower (the veraPDF profile has it reversed).
    type0.cid_system_info = system("Adobe", "Japan1", 5);
    assert_eq!(evaluate(id, vec![type0.clone()]), RuleOutcome::Passed);
    type0.cid_system_info = system("Adobe", "Japan1", 3);
    assert!(failed(&evaluate(id, vec![type0.clone()])));
    type0.cid_system_info = system("Adobe", "GB1", 0);
    assert!(failed(&evaluate(id, vec![type0.clone()])));
    // Identity CMaps go with any CIDFont, even one without CIDSystemInfo.
    type0.encoding = FontEncoding::Name(b"Identity-V".to_vec());
    type0.cid_system_info = None;
    assert_eq!(evaluate(id, vec![type0.clone()]), RuleOutcome::Passed);
    // An embedded CMap carries its own CIDSystemInfo.
    type0.encoding = cmap_stream("Custom", system("Adobe", "Korea1", 1));
    type0.cid_system_info = system("Adobe", "Korea1", 2);
    assert_eq!(evaluate(id, vec![type0.clone()]), RuleOutcome::Passed);
    type0.cid_system_info = system("Adobe", "Korea1", 0);
    assert!(failed(&evaluate(id, vec![type0.clone()])));
    type0.cid_system_info = system("Other", "Korea1", 2);
    assert!(failed(&evaluate(id, vec![type0])));
}

#[test]
fn embedded_cmap_programs() {
    let mut base = font("Type0", "X");
    base.encoding = cmap_stream("Custom", None);
    let with = |dict_wmode, program| {
        let mut type0 = base.clone();
        if let FontEncoding::Stream {
            dict_wmode: d,
            program: p,
            ..
        } = &mut type0.encoding
        {
            *d = dict_wmode;
            *p = program;
        }
        type0
    };
    let read = |wmode, usecmap: Vec<&str>| CMapProgram::Read {
        wmode,
        usecmap: usecmap.into_iter().map(|n| n.as_bytes().to_vec()).collect(),
        max_cid: 0,
        mappings: Box::default(),
    };
    let cids = |max_cid| CMapProgram::Read {
        wmode: None,
        usecmap: Vec::new(),
        max_cid,
        mappings: Box::default(),
    };
    let limit = "R-6.1.13-10";
    assert_eq!(
        evaluate(limit, vec![with(None, cids(65_535))]),
        RuleOutcome::Passed
    );
    assert!(failed(&evaluate(limit, vec![with(None, cids(65_536))])));
    let wmode = "R-6.2.11.3.3-2";
    assert_eq!(
        evaluate(wmode, vec![with(None, read(Some(0), vec![]))]),
        RuleOutcome::Passed
    );
    assert_eq!(
        evaluate(wmode, vec![with(Some(1), read(Some(1), vec![]))]),
        RuleOutcome::Passed
    );
    assert!(failed(&evaluate(
        wmode,
        vec![with(Some(1), read(None, vec![]))]
    )));
    assert!(failed(&evaluate(
        wmode,
        vec![with(None, CMapProgram::Invalid)]
    )));
    let references = "R-6.2.11.3.3-3";
    assert_eq!(
        evaluate(references, vec![with(None, read(None, vec!["Identity-H"]))]),
        RuleOutcome::Passed
    );
    assert!(failed(&evaluate(
        references,
        vec![with(None, read(None, vec!["Custom"]))]
    )));
    let mut by_dictionary = with(None, read(None, vec![]));
    if let FontEncoding::Stream { use_cmap, .. } = &mut by_dictionary.encoding {
        *use_cmap = ReferencedCMap::Name(b"Other-H".to_vec());
    }
    assert!(failed(&evaluate(references, vec![by_dictionary])));
    // A predefined CMap name is not an embedded CMap.
    let mut predefined = font("Type0", "X");
    predefined.encoding = FontEncoding::Name(b"Identity-H".to_vec());
    for id in [wmode, references] {
        assert_eq!(
            evaluate(id, vec![predefined.clone()]),
            RuleOutcome::NotApplicable
        );
    }
}

fn with_program(mut f: FontFact, program: FontProgram) -> FontFact {
    f.descriptor.as_mut().unwrap().program = program;
    f
}

fn sfnt(cmaps: &[(u16, u16)]) -> FontProgram {
    FontProgram::TrueType(SfntFacts {
        cff: false,
        cmaps: cmaps.to_vec(),
        num_glyphs: Some(3),
        h_metrics: 3,
        units_per_em: 1000,
        advances: vec![500; 3],
        subtables: Vec::new(),
        post_names: None,
    })
}

fn true_type(flags: i64, cmaps: &[(u16, u16)]) -> FontFact {
    let mut f = with_program(font("TrueType", "Arial"), sfnt(cmaps));
    f.descriptor.as_mut().unwrap().flags = Some(flags);
    f
}

#[test]
fn truetype_cmap_subtables() {
    let (non_symbolic, symbolic) = (32, 4);
    for (flags, cmaps, one, four) in [
        (non_symbolic, &[(3, 1)][..], true, true),
        (non_symbolic, &[(3, 0)][..], false, true),
        (non_symbolic, &[(3, 0), (1, 0)][..], true, true),
        (non_symbolic, &[][..], false, true),
        (symbolic, &[][..], true, false),
        (symbolic, &[(1, 0)][..], true, true),
        (symbolic, &[(1, 0), (3, 1)][..], true, false),
        (symbolic, &[(1, 0), (3, 0)][..], true, true),
    ] {
        let f = true_type(flags, cmaps);
        assert_eq!(
            evaluate("R-6.2.11.6-1", vec![f.clone()]) == RuleOutcome::Passed,
            one,
            "{flags} {cmaps:?}"
        );
        assert_eq!(
            evaluate("R-6.2.11.6-4", vec![f]) == RuleOutcome::Passed,
            four,
            "{flags} {cmaps:?}"
        );
    }
    // No program object: unread, malformed, or not TrueType.
    for f in [
        font("TrueType", "Arial"),
        with_program(
            font("TrueType", "Arial"),
            FontProgram::Malformed("no hhea table"),
        ),
        with_program(font("Type1", "X"), sfnt(&[])),
    ] {
        assert_eq!(
            evaluate("R-6.2.11.6-1", vec![f]),
            RuleOutcome::NotApplicable
        );
    }
}

fn differences(names: &[&str]) -> FontEncoding {
    let mut items = vec![DifferencesItem::Code(32)];
    items.extend(
        names
            .iter()
            .map(|n| DifferencesItem::Name(n.as_bytes().to_vec())),
    );
    FontEncoding::Dictionary {
        base_encoding: name("WinAnsiEncoding"),
        differences: Differences::Array(items),
    }
}

#[test]
fn non_symbolic_truetype_encodings() {
    let passes = |f: &FontFact| evaluate("R-6.2.11.6-2", vec![f.clone()]) == RuleOutcome::Passed;
    let mut f = true_type(32, &[(3, 1)]);
    // No Encoding, or one other than MacRoman/WinAnsi, fails.
    assert!(!passes(&f));
    f.encoding = FontEncoding::Name(b"StandardEncoding".to_vec());
    assert!(!passes(&f));
    f.encoding = FontEncoding::Name(b"MacRomanEncoding".to_vec());
    assert!(passes(&f));
    // Differences with Adobe Glyph List names (and .notdef) and a (3,1) cmap.
    f.encoding = differences(&["space", "Euro", ".notdef"]);
    assert!(passes(&f));
    f.encoding = differences(&["space", "g12"]);
    assert!(!passes(&f));
    let mut no_unicode_cmap = true_type(32, &[(1, 0)]);
    no_unicode_cmap.encoding = differences(&["space"]);
    assert!(!passes(&no_unicode_cmap));
    // Without an embedded program any names pass; an unreadable one fails.
    let mut unembedded = font("TrueType", "Arial");
    unembedded.encoding = differences(&["g12"]);
    assert!(passes(&unembedded));
    let malformed = with_program(unembedded, FontProgram::Malformed("no hhea table"));
    assert!(!passes(&malformed));
    // Symbolic fonts are not subject to it.
    let symbolic = true_type(4, &[(3, 0)]);
    assert!(passes(&symbolic));
}

#[test]
fn cidfonttype2_needs_a_cid_to_gid_map() {
    let descendant = |map, program| {
        let mut f = with_program(font("CIDFontType2", "Batang"), program);
        f.role = FontRole::Descendant;
        f.cid_to_gid_map = map;
        f
    };
    for (map, program, expected) in [
        (CidToGidMap::Identity, sfnt(&[]), Some(true)),
        (CidToGidMap::Stream(vec![0]), sfnt(&[]), Some(true)),
        (CidToGidMap::Absent, sfnt(&[]), Some(false)),
        (CidToGidMap::Malformed, sfnt(&[]), Some(false)),
        (
            CidToGidMap::Absent,
            FontProgram::Malformed("no hmtx table"),
            Some(true),
        ),
        (CidToGidMap::Absent, FontProgram::Undecodable, Some(true)),
        (CidToGidMap::Absent, FontProgram::None, Some(true)),
        (CidToGidMap::Undecodable, sfnt(&[]), Some(true)),
    ] {
        let outcome = evaluate("R-6.2.11.3.2-1", vec![descendant(map.clone(), program)]);
        match expected {
            Some(true) => assert_eq!(outcome, RuleOutcome::Passed, "{map:?}"),
            Some(false) => assert!(failed(&outcome), "{map:?}"),
            None => assert!(matches!(outcome, RuleOutcome::Indeterminate(_)), "{map:?}"),
        }
    }
    assert_eq!(
        evaluate("R-6.2.11.3.2-1", vec![font("TrueType", "Arial")]),
        RuleOutcome::NotApplicable
    );
}

fn names(list: &[&str]) -> Vec<Vec<u8>> {
    list.iter().map(|n| n.as_bytes().to_vec()).collect()
}

#[test]
fn type1_charsets_list_the_program_glyphs() {
    let type1 = |base: &str, char_set: Option<&[&str]>, program: FontProgram| {
        let mut f = with_program(font("Type1", base), program);
        f.descriptor.as_mut().unwrap().char_set = char_set.map(names);
        f
    };
    let glyphs = |list: &[&str]| {
        FontProgram::Type1(Type1Facts {
            glyphs: names(list),
            widths: std::collections::BTreeMap::new(),
            encoding: std::collections::BTreeMap::new(),
        })
    };
    let program = &[".notdef", "A", "B"][..];
    for (base, char_set, program, passes) in [
        ("ABCDEF+X", Some(&["A", "B"][..]), glyphs(program), true),
        (
            "ABCDEF+X",
            Some(&["Z", "A", "B"][..]),
            glyphs(program),
            false,
        ),
        (
            "ABCDEF+X",
            Some(&[".notdef", "A", "B"][..]),
            glyphs(program),
            true,
        ),
        ("ABCDEF+X", Some(&["A"][..]), glyphs(program), false),
        ("ABCDEF+X", Some(&["A", "C"][..]), glyphs(program), false),
        // ISO 19005-3 §6.2.11.4.2 applies to fonts that are not subsets
        // too (the veraPDF profile only checks subsets).
        ("X", Some(&["A"][..]), glyphs(program), false),
        ("X", Some(&["A", "B"][..]), glyphs(program), true),
        // No CharSet, no program.
        ("ABCDEF+X", None, glyphs(program), true),
        (
            "ABCDEF+X",
            Some(&["A"][..]),
            FontProgram::Malformed("x"),
            true,
        ),
        (
            "ABCDEF+X",
            Some(&["A", "B"][..]),
            FontProgram::Cff(CffFacts {
                glyphs: 3,
                charset: CffCharset::Names(names(program)),
                encoding: None,
                widths: None,
            }),
            true,
        ),
    ] {
        let outcome = evaluate("R-6.2.11.4.2-1", vec![type1(base, char_set, program)]);
        assert_eq!(
            outcome == RuleOutcome::Passed,
            passes,
            "{base} {char_set:?} {outcome:?}"
        );
    }
}

#[test]
fn cidfont_cidsets_list_the_program_cids() {
    let cid_font = |subtype, map, program, cid_set| {
        // Not a subset: ISO 19005-3 §6.2.11.4.2 applies all the same.
        let mut f = with_program(font(subtype, "X"), program);
        f.role = FontRole::Descendant;
        f.cid_to_gid_map = map;
        f.descriptor.as_mut().unwrap().cid_set = cid_set;
        f
    };
    let cff = |pairs: &[(u32, u32)]| {
        FontProgram::Cff(CffFacts {
            glyphs: 3,
            charset: CffCharset::Cids(pairs.to_vec()),
            encoding: None,
            widths: None,
        })
    };
    // CIDs 0, 1 and 5: bits 1 and 5 (0x44); bit 0 does not matter.
    let pairs = &[(0, 0), (1, 1), (5, 2)][..];
    for (map, program, cid_set, passes) in [
        (
            CidToGidMap::Absent,
            cff(pairs),
            CidSet::Bytes(vec![0x44]),
            true,
        ),
        (
            CidToGidMap::Absent,
            cff(pairs),
            CidSet::Bytes(vec![0xc4, 0]),
            true,
        ),
        (
            CidToGidMap::Absent,
            cff(pairs),
            CidSet::Bytes(vec![0x40]),
            false,
        ),
        (
            CidToGidMap::Absent,
            cff(pairs),
            CidSet::Bytes(vec![0x46]),
            false,
        ),
        (CidToGidMap::Absent, cff(pairs), CidSet::Undecodable, false),
        (CidToGidMap::Absent, cff(pairs), CidSet::Absent, true),
        // TrueType, Identity: CIDs 0..h_metrics (3), glyphs < 3.
        (
            CidToGidMap::Identity,
            sfnt(&[]),
            CidSet::Bytes(vec![0x60]),
            true,
        ),
        (
            CidToGidMap::Identity,
            sfnt(&[]),
            CidSet::Bytes(vec![0x40]),
            false,
        ),
        (
            CidToGidMap::Identity,
            sfnt(&[]),
            CidSet::Bytes(vec![0x70]),
            false,
        ),
        // A CIDToGIDMap stream: CID 1 -> GID 2, CID 2 -> GID 9 (absent).
        (
            CidToGidMap::Stream(vec![0, 2, 9]),
            sfnt(&[]),
            CidSet::Bytes(vec![0x40]),
            true,
        ),
        (
            CidToGidMap::Stream(vec![0, 2, 9]),
            sfnt(&[]),
            CidSet::Bytes(vec![0x60]),
            false,
        ),
    ] {
        let subtype = if matches!(program, FontProgram::Cff(_)) {
            "CIDFontType0"
        } else {
            "CIDFontType2"
        };
        let outcome = evaluate(
            "R-6.2.11.4.2-2",
            vec![cid_font(subtype, map.clone(), program, cid_set.clone())],
        );
        assert_eq!(
            outcome == RuleOutcome::Passed,
            passes,
            "{map:?} {cid_set:?} {outcome:?}"
        );
    }
}

fn numbered(mut f: FontFact, num: u32) -> FontFact {
    let id = ObjRef { num, generation: 0 };
    f.object = Some(id);
    f.key = FontKey::Object(id);
    f
}

#[test]
fn fonts_used_for_visible_text_are_embedded() {
    let embedded = numbered(with_program(font("TrueType", "Arial"), sfnt(&[(3, 1)])), 5);
    let missing = numbered(
        with_program(font("Type1", "Helvetica"), FontProgram::None),
        6,
    );
    let type3 = numbered(font("Type3", "T3"), 7);
    let id = "R-6.2.11.4.1-1";
    let fonts = || vec![embedded.clone(), missing.clone(), type3.clone()];
    assert_eq!(evaluate_with(id, fonts(), &[(5, 0)]), RuleOutcome::Passed);
    assert!(failed(&evaluate_with(id, fonts(), &[(5, 0), (6, 2)])));
    // Invisible text, Type 3 fonts and unused fonts need no program.
    assert_eq!(
        evaluate_with(id, fonts(), &[(6, 3), (7, 0)]),
        RuleOutcome::Passed
    );
    assert_eq!(
        evaluate_with(id, fonts(), &[(6, 3)]),
        RuleOutcome::NotApplicable
    );
    assert_eq!(evaluate_with(id, fonts(), &[]), RuleOutcome::NotApplicable);
    // A Type 0 font's descendant must embed its program.
    let mut type0 = numbered(font("Type0", "X"), 8);
    type0.descendant = Some(FontKey::Object(ObjRef {
        num: 9,
        generation: 0,
    }));
    let mut descendant = numbered(
        with_program(font("CIDFontType2", "X"), FontProgram::None),
        9,
    );
    descendant.role = FontRole::Descendant;
    assert!(failed(&evaluate_with(
        id,
        vec![type0.clone(), descendant.clone()],
        &[(8, 0)]
    )));
    descendant = with_program(descendant, sfnt(&[]));
    assert_eq!(
        evaluate_with(id, vec![type0, descendant], &[(8, 0)]),
        RuleOutcome::Passed
    );
    // An unread program leaves it open.
    let unread = numbered(with_program(font("Type1", "X"), FontProgram::Unread), 10);
    assert!(matches!(
        evaluate_with(id, vec![unread], &[(10, 0)]),
        RuleOutcome::Indeterminate(_)
    ));
}

fn glyph(
    code: u32,
    mode: i64,
    present: Option<bool>,
    widths: Option<(f64, f64)>,
    name: &str,
) -> GlyphFact {
    GlyphFact {
        font: FontKey::Object(ObjRef {
            num: 5,
            generation: 0,
        }),
        code,
        rendering_mode: mode,
        present,
        width_dictionary: widths.map(|(d, _)| Width(d)),
        width_program: widths.map(|(_, p)| Width(p)),
        name: (!name.is_empty()).then(|| name.as_bytes().to_vec()),
        standard_mapping: None,
    }
}

fn evaluate_glyphs(id: &str, glyphs: Vec<GlyphFact>) -> RuleOutcome {
    let rule = Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap();
    let mut set = EvidenceSet::default();
    set.glyphs = Some(observed(glyphs));
    rule.evaluate(&set)
}

#[test]
fn glyph_rules() {
    let fine = glyph(65, 0, Some(true), Some((500.0, 500.4)), "A");
    for id in ["R-6.2.11.4.1-2", "R-6.2.11.5-1", "R-6.2.11.8-1"] {
        assert_eq!(
            evaluate_glyphs(id, vec![fine.clone()]),
            RuleOutcome::Passed,
            "{id}"
        );
        assert_eq!(
            evaluate_glyphs(id, vec![]),
            RuleOutcome::NotApplicable,
            "{id}"
        );
    }
    // Missing glyphs and width mismatches count outside rendering mode 3.
    let missing = glyph(66, 0, Some(false), Some((500.0, 502.0)), "B");
    assert!(failed(&evaluate_glyphs(
        "R-6.2.11.4.1-2",
        vec![missing.clone()]
    )));
    assert!(failed(&evaluate_glyphs("R-6.2.11.5-1", vec![missing])));
    let invisible = glyph(66, 3, Some(false), Some((500.0, 502.0)), "B");
    assert_eq!(
        evaluate_glyphs("R-6.2.11.4.1-2", vec![invisible.clone()]),
        RuleOutcome::Passed
    );
    assert_eq!(
        evaluate_glyphs("R-6.2.11.5-1", vec![invisible]),
        RuleOutcome::Passed
    );
    // Unknown presence or widths pass.
    let unknown = glyph(67, 0, None, None, "");
    assert_eq!(
        evaluate_glyphs("R-6.2.11.4.1-2", vec![unknown.clone()]),
        RuleOutcome::Passed
    );
    assert_eq!(
        evaluate_glyphs("R-6.2.11.5-1", vec![unknown]),
        RuleOutcome::Passed
    );
    // .notdef fails in every rendering mode.
    let notdef = glyph(0, 3, None, None, ".notdef");
    assert!(failed(&evaluate_glyphs("R-6.2.11.8-1", vec![notdef])));
}
