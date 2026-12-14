//! Glyph facts of text shows, through a document (Type 3 fonts).

#![allow(clippy::unwrap_used)]

mod common;

use common::collect;
use strictpdf_verification::{FactKind, Width};
use test_pdf::{E, Pdf, zero};

/// Code, rendering mode, presence, dictionary and program widths.
type Seen = (u32, i64, Option<bool>, Option<f64>, Option<f64>);

/// One page showing `content` with the Type 3 font /T3 (5 0 R), whose
/// glyph `a` (code 97) has width 600 and `b` (code 98) none.
fn glyphs(content: &str) -> Vec<Seen> {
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
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] \
                 /Resources << /Font << /T3 5 0 R >> >> /Contents 4 0 R >>",
            )),
        ),
        (4, E::Used(pdf.stream_obj(4, "", content.as_bytes()))),
        (
            5,
            E::Used(pdf.obj(
                5,
                "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] \
                 /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 6 0 R >> \
                 /Encoding << /Differences [97 /a /b] >> /FirstChar 97 /LastChar 98 \
                 /Widths [600 0] >>",
            )),
        ),
        (6, E::Used(pdf.stream_obj(6, "", b"600 0 d0 0 0 1 1 re f"))),
    ];
    pdf.classic(&entries, "/Size 7 /Root 1 0 R");
    let facts = collect(&pdf.bytes, FactKind::Glyphs).glyphs.unwrap();
    assert!(facts.completeness.is_complete(), "{:?}", facts.completeness);
    let mut found: Vec<_> = facts
        .observations
        .iter()
        .map(|o| {
            let g = &o.fact;
            (
                g.code,
                g.rendering_mode,
                g.present,
                g.width_dictionary.map(|Width(w)| w),
                g.width_program.map(|Width(w)| w),
            )
        })
        .collect();
    found.sort_by_key(|g| (g.0, g.1));
    found
}

#[test]
fn text_shows_give_one_glyph_per_code_and_mode() {
    let found = glyphs("BT /T3 1 Tf (aa) Tj [(a) 10 (b)] TJ 3 Tr (a) ' ET");
    assert_eq!(
        found,
        vec![
            (97, 0, Some(true), Some(600.0), Some(600.0)),
            (97, 3, Some(true), Some(600.0), Some(600.0)),
            (98, 0, Some(false), Some(0.0), Some(0.0)),
        ]
    );
}
