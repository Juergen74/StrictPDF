//! Font dictionary facts (R-6.2.11.2, R-6.2.11.3.3, R-6.2.11.6).

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use std::collections::BTreeMap;
use strictpdf_core::ObjRef;

use strictpdf_verification::{
    CMapMappings, CMapProgram, CidRange, CidSet, CidToGidMap, CidWidths, Differences,
    DifferencesItem, FactKind, FontEncoding, FontFact, FontFileKey, FontKey, FontProgram, FontRole,
    NameEntry, ReferencedCMap, Width,
};
use test_pdf::{E, Pdf, zero};

/// One page (3) with `/Resources << /Font << /F1 5 0 R >> >>`; objects from
/// 5; a body starting with `stream ` is a stream with the rest as its
/// dictionary entries, then ` | ` and its data.
fn fonts(objects: &[&str]) -> Vec<FontFact> {
    fonts_with(objects, b"")
}

/// [`fonts`], with the stream data `PROGRAM` replaced by `program`.
fn fonts_with(objects: &[&str], program: &[u8]) -> Vec<FontFact> {
    let mut pdf = Pdf::new();
    let mut entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
            )),
        ),
        (4, E::Used(pdf.stream_obj(4, "", b"BT /F1 1 Tf ET"))),
    ];
    for (i, body) in objects.iter().enumerate() {
        let number = u32::try_from(i).unwrap() + 5;
        let at = match body.strip_prefix("stream ") {
            Some(rest) => {
                let (dict, data) = rest.split_once(" | ").unwrap_or((rest, "x"));
                let data = if data == "PROGRAM" {
                    program
                } else {
                    data.as_bytes()
                };
                pdf.stream_obj(number, dict, data)
            }
            None => pdf.obj(number, body),
        };
        entries.push((number, E::Used(at)));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    let set = collect(&pdf.bytes, FactKind::Fonts);
    let found = set.fonts.unwrap();
    assert!(found.completeness.is_complete());
    found.observations.into_iter().map(|o| o.fact).collect()
}

fn name(n: &str) -> NameEntry {
    NameEntry::Name(n.as_bytes().to_vec())
}

#[test]
fn simple_font_entries_and_descriptor() {
    let found = fonts(&[
        "<< /Type /Font /Subtype /TrueType /BaseFont /Arial /FirstChar 32 /LastChar 33.0 \
         /Widths 6 0 R /Encoding << /BaseEncoding /WinAnsiEncoding /Differences [32 /space] >> \
         /FontDescriptor 7 0 R >>",
        "[250 300]",
        "<< /Type /FontDescriptor /Flags 4 /FontFile2 8 0 R >>",
        "stream /Subtype /OpenType",
    ]);
    assert_eq!(found.len(), 1);
    let f = &found[0];
    assert_eq!(
        f.object,
        Some(ObjRef {
            num: 5,
            generation: 0
        })
    );
    assert_eq!(f.role, FontRole::Resource);
    assert_eq!(f.type_entry, name("Font"));
    assert_eq!(f.base_font, name("Arial"));
    assert_eq!(
        (f.first_char, f.last_char, f.widths.clone()),
        (
            Some(32),
            Some(33),
            Some(vec![Some(Width(250.0)), Some(Width(300.0))])
        )
    );
    assert_eq!(
        f.encoding,
        FontEncoding::Dictionary {
            base_encoding: name("WinAnsiEncoding"),
            differences: Differences::Array(vec![
                DifferencesItem::Code(32),
                DifferencesItem::Name(b"space".to_vec())
            ])
        }
    );
    let descriptor = f.descriptor.as_ref().unwrap();
    assert!(descriptor.symbolic());
    let file = descriptor.font_file.as_ref().unwrap();
    assert_eq!(file.key, FontFileKey::FontFile2);
    assert_eq!(
        file.object,
        ObjRef {
            num: 8,
            generation: 0
        }
    );
    assert_eq!(file.subtype, name("OpenType"));
    assert_eq!(
        descriptor.program,
        FontProgram::Malformed("shorter than the sfnt header")
    );
    assert_eq!(descriptor.char_set, None);
    assert_eq!(descriptor.cid_set, CidSet::Absent);
    assert_eq!(f.cid_to_gid_map, CidToGidMap::Absent);
}

/// An sfnt program with hhea, hmtx, maxp and a cmap with `cmaps` records.
fn sfnt(cmaps: &[(u16, u16)]) -> Vec<u8> {
    let mut cmap = vec![0, 0];
    cmap.extend_from_slice(&u16::try_from(cmaps.len()).unwrap().to_be_bytes());
    for (platform, encoding) in cmaps {
        cmap.extend_from_slice(&platform.to_be_bytes());
        cmap.extend_from_slice(&encoding.to_be_bytes());
        cmap.extend_from_slice(&[0; 4]);
    }
    let maxp = vec![0, 0, 0x50, 0, 0, 7];
    let tables: [(&[u8; 4], Vec<u8>); 4] = [
        (b"cmap", cmap),
        (b"hhea", vec![0; 36]),
        (b"hmtx", vec![0; 4]),
        (b"maxp", maxp),
    ];
    let mut out = vec![0, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0];
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&u32::try_from(offset).unwrap().to_be_bytes());
        out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        offset += data.len();
        body.extend_from_slice(data);
    }
    out.extend_from_slice(&body);
    out
}

#[test]
fn truetype_programs_are_read() {
    let program = sfnt(&[(1, 0), (3, 1)]);
    let found = fonts_with(
        &[
            "<< /Type /Font /Subtype /TrueType /BaseFont /Arial /FontDescriptor 6 0 R >>",
            "<< /Type /FontDescriptor /Flags 32 /FontFile2 7 0 R >>",
            "stream /Length1 1 | PROGRAM",
        ],
        &program,
    );
    let FontProgram::TrueType(sfnt) = &found[0].descriptor.as_ref().unwrap().program else {
        panic!("not a TrueType program");
    };
    assert!(!sfnt.cff);
    assert_eq!(sfnt.cmaps, vec![(1, 0), (3, 1)]);
    assert_eq!((sfnt.num_glyphs, sfnt.h_metrics), (Some(7), 0));
    assert_eq!(sfnt.units_per_em, 2048);
}

/// The program the descriptor of a font with `subtype` reads, given its
/// descriptor entries and one stream (object 7).
fn program(subtype: &str, entries: &str, stream: &str) -> FontProgram {
    let font = format!("<< /Type /Font /Subtype /{subtype} /BaseFont /X /FontDescriptor 6 0 R >>");
    let descriptor = format!("<< /Type /FontDescriptor /Flags 32 {entries} >>");
    let found = fonts(&[&font, &descriptor, stream]);
    found[0].descriptor.clone().unwrap().program
}

#[test]
fn the_program_a_font_kind_reads() {
    let malformed = |subtype, entries, stream, problem| {
        assert_eq!(
            program(subtype, entries, stream),
            FontProgram::Malformed(problem),
            "{subtype} {entries} {stream}"
        );
    };
    malformed(
        "Type1",
        "/FontFile 7 0 R",
        "stream /Length1 1",
        "no eexec section",
    );
    malformed(
        "Type1",
        "/FontFile3 7 0 R",
        "stream /Subtype /Type1C",
        "the CFF data is truncated",
    );
    malformed(
        "Type1",
        "/FontFile3 7 0 R",
        "stream /Subtype /OpenType",
        "shorter than the sfnt header",
    );
    malformed(
        "TrueType",
        "/FontFile3 7 0 R",
        "stream /Subtype /OpenType",
        "shorter than the sfnt header",
    );
    malformed(
        "MMType1",
        "/FontFile 7 0 R",
        "stream /Length1 1",
        "no eexec section",
    );
    // Keys and subtypes a kind does not read.
    for (subtype, entries, stream) in [
        ("Type1", "/FontFile2 7 0 R", "stream /Length1 1"),
        (
            "Type1",
            "/FontFile3 7 0 R",
            "stream /Subtype /CIDFontType0C",
        ),
        ("TrueType", "/FontFile 7 0 R", "stream /Length1 1"),
        ("Type3", "/FontFile 7 0 R", "stream /Length1 1"),
        ("Type1", "", "null"),
    ] {
        assert_eq!(
            program(subtype, entries, stream),
            FontProgram::None,
            "{subtype} {entries} {stream}"
        );
    }
}

#[test]
fn charset_and_cidset_entries() {
    let found = fonts(&[
        "<< /Type /Font /Subtype /Type1 /BaseFont /ABCDEF+X /FontDescriptor 6 0 R >>",
        "<< /Type /FontDescriptor /Flags 32 /CharSet (/A/B /c.alt) /CIDSet 7 0 R >>",
        "stream /Length1 1 | 01",
    ]);
    let descriptor = found[0].descriptor.as_ref().unwrap();
    assert_eq!(
        descriptor.char_set,
        Some(vec![b"A".to_vec(), b"B".to_vec(), b"c.alt".to_vec()])
    );
    // CIDSet is read for CIDFonts only.
    assert_eq!(descriptor.cid_set, CidSet::Absent);
    let found = fonts(&[
        "<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H \
         /DescendantFonts [6 0 R] >>",
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /X /FontDescriptor 7 0 R >>",
        "<< /Type /FontDescriptor /Flags 32 /CIDSet 8 0 R >>",
        "stream /Length1 1 | 01",
    ]);
    assert_eq!(
        found[1].descriptor.as_ref().unwrap().cid_set,
        CidSet::Bytes(b"01".to_vec())
    );
}

#[test]
fn cid_to_gid_maps() {
    for (entry, expected) in [
        ("/CIDToGIDMap /Identity", CidToGidMap::Identity),
        ("/CIDToGIDMap 8 0 R", CidToGidMap::Stream(vec![0x3031])),
        ("/CIDToGIDMap /Custom", CidToGidMap::Malformed),
        ("", CidToGidMap::Absent),
    ] {
        let descendant = format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X {entry} >>");
        let found = fonts(&[
            "<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H \
             /DescendantFonts [6 0 R] >>",
            &descendant,
            "null",
            "stream /Length1 1 | 01",
        ]);
        assert_eq!(found[1].cid_to_gid_map, expected, "{entry}");
    }
}

#[test]
fn type0_fonts_bring_their_descendant() {
    let found = fonts(&[
        "<< /Type /Font /Subtype /Type0 /BaseFont /X-Identity-H /Encoding 6 0 R \
         /DescendantFonts [7 0 R] >>",
        "stream /Type /CMap /CMapName /Custom-H /WMode 1 /UseCMap /Identity-H | \
         /CIDInit /ProcSet findresource begin 12 dict begin begincmap /UniJIS-UCS2-H usecmap \
         /WMode 0 def /WMode 1 def 1 begincodespacerange <00> <FF> endcodespacerange \
         2 begincidrange <0000> <00FF> 65000 <0100> <0101> 10 endcidrange \
         1 begincidchar <01> 500 endcidchar endcmap",
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X /FontDescriptor << /Flags 32 >> \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
         /W [1 [500 600] 10 20 700 30 /Bad 40 41 42] /DW 900 >>",
    ]);
    assert_eq!(found.len(), 2);
    // As in veraPDF, an item after a first CID that is neither a last CID
    // nor an array is skipped with that CID.
    assert_eq!(
        found[1].cid_widths,
        Some(CidWidths {
            singles: BTreeMap::from([(1, Width(500.0)), (2, Width(600.0))]),
            ranges: vec![(10, 20, Width(700.0)), (40, 41, Width(42.0))],
        })
    );
    assert_eq!(found[1].default_cid_width, Some(Width(900.0)));
    assert_eq!(
        found[0].encoding,
        FontEncoding::Stream {
            object: ObjRef {
                num: 6,
                generation: 0
            },
            cmap_name: name("Custom-H"),
            cid_system_info: None,
            dict_wmode: Some(1),
            use_cmap: ReferencedCMap::Name(b"Identity-H".to_vec()),
            program: CMapProgram::Read {
                wmode: Some(1),
                usecmap: vec![b"UniJIS-UCS2-H".to_vec()],
                max_cid: 65_255,
                // Mappings defined later are looked up first.
                mappings: Box::new(CMapMappings {
                    codespaces: vec![(vec![0], vec![0xFF])],
                    cids: vec![
                        CidRange {
                            first: 1,
                            last: 1,
                            cid: 500
                        },
                        CidRange {
                            first: 0x100,
                            last: 0x101,
                            cid: 10
                        },
                        CidRange {
                            first: 0,
                            last: 0xFF,
                            cid: 65_000
                        },
                    ],
                    notdefs: Vec::new(),
                    unknown_usecmap: true,
                }),
            },
        }
    );
    assert_eq!(found[1].role, FontRole::Descendant);
    let info = found[1].cid_system_info.clone().unwrap();
    assert_eq!(info.registry.as_deref(), Some(b"Adobe".as_slice()));
    assert_eq!(info.ordering.as_deref(), Some(b"Identity".as_slice()));
    assert_eq!(info.supplement, Some(0));
    // The Type 0 font carries its descendant's CIDSystemInfo.
    assert_eq!(found[0].cid_system_info, Some(info));
    assert_eq!(found[1].subtype, name("CIDFontType2"));
    let descriptor = found[1].descriptor.as_ref().unwrap();
    assert!(!descriptor.symbolic());
    assert!(descriptor.font_file.is_none());
}

#[test]
fn text_shows_follow_tf_tr_and_the_graphics_state() {
    let mut pdf = Pdf::new();
    let entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << /Font << /F1 5 0 R \
                 /F2 << /Type /Font /Subtype /Type1 /BaseFont /Courier >> >> \
                 /ExtGState << /G << /Font [5 0 R 10] >> >> >> /Contents 4 0 R >>",
            )),
        ),
        (
            4,
            E::Used(pdf.stream_obj(
                4,
                "",
                b"(x) Tj BT /F1 12 Tf (a) Tj 3 Tr (b) Tj (b) Tj q 0 Tr /F2 9 Tf [(c)] TJ Q \
                  (d) ' /Missing 1 Tf 1 Tr (e) Tj /G gs 2 Tr 0 0 (f) \" ET",
            )),
        ),
        (
            5,
            E::Used(pdf.obj(5, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")),
        ),
    ];
    pdf.classic(&entries, "/Size 6 /Root 1 0 R");
    let set = collect(&pdf.bytes, FactKind::TextShows);
    let shows = set.text_shows.unwrap();
    assert!(shows.completeness.is_complete());
    let found: Vec<(FontKey, i64)> = shows
        .observations
        .iter()
        .map(|o| (o.fact.font.clone(), o.fact.rendering_mode))
        .collect();
    let f1 = FontKey::Object(ObjRef {
        num: 5,
        generation: 0,
    });
    assert_eq!(found.len(), 4, "{found:?}");
    assert_eq!(found[0], (f1.clone(), 0));
    assert_eq!(found[1], (f1.clone(), 3));
    assert!(matches!(found[2], (FontKey::Direct { .. }, 0)));
    assert_eq!(found[3], (f1.clone(), 2));
    // The direct font's key is the one its font fact carries.
    let fonts = collect(&pdf.bytes, FactKind::Fonts).fonts.unwrap();
    assert!(
        fonts
            .observations
            .iter()
            .any(|o| o.fact.key == found[2].0 && o.fact.base_font == name("Courier"))
    );
}
