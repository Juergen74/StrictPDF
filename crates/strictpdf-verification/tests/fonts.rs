//! Font dictionary facts (R-6.2.11.2, R-6.2.11.3.3, R-6.2.11.6).

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_core::ObjRef;
use strictpdf_verification::{
    CMapProgram, FactKind, FontEncoding, FontFact, FontFileKey, FontRole, NameEntry, ReferencedCMap,
};
use test_pdf::{E, Pdf, zero};

/// One page (3) with `/Resources << /Font << /F1 5 0 R >> >>`; objects from
/// 5; a body starting with `stream ` is a stream with the rest as its
/// dictionary entries, then ` | ` and its data.
fn fonts(objects: &[&str]) -> Vec<FontFact> {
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
                pdf.stream_obj(number, dict, data.as_bytes())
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
        (f.first_char, f.last_char, f.widths),
        (Some(32), Some(33), Some(2))
    );
    assert_eq!(
        f.encoding,
        FontEncoding::Dictionary {
            base_encoding: name("WinAnsiEncoding"),
            differences: true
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
}

#[test]
fn type0_fonts_bring_their_descendant() {
    let found = fonts(&[
        "<< /Type /Font /Subtype /Type0 /BaseFont /X-Identity-H /Encoding 6 0 R \
         /DescendantFonts [7 0 R] >>",
        "stream /Type /CMap /CMapName /Custom-H /WMode 1 /UseCMap /Identity-H | \
         /CIDInit /ProcSet findresource begin 12 dict begin begincmap /UniJIS-UCS2-H usecmap \
         /WMode 0 def /WMode 1 def 1 begincodespacerange <00> <FF> endcodespacerange endcmap",
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X /FontDescriptor << /Flags 32 >> \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>",
    ]);
    assert_eq!(found.len(), 2);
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
