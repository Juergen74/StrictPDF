//! ICCBased CMYK sides painted with the overprint state, forms and Type 3
//! glyphs inheriting it.

#![allow(clippy::unwrap_used)]

mod common;

use common::collect;
use strictpdf_verification::{ContentContext, FactKind};
use test_pdf::{E, Pdf, zero};

/// Paints `page` with shared resources; `/Inner` is a form with content
/// `form`. Returns (context, stroke, overprint, mode) for each fact.
fn facts(page: &str, form: &str, defaults: &str) -> Vec<(ContentContext, bool, bool, i64)> {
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
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources 4 0 R \
                 /Contents 5 0 R >>",
            )),
        ),
        (
            4,
            E::Used(pdf.obj(
                4,
                &format!(
                    "<< /ColorSpace << /Cmyk [/ICCBased 6 0 R] /Rgb [/ICCBased 7 0 R] \
                     /Ix [/Indexed 8 0 R 1 <0000000000000000>] {defaults} >> \
                     /ExtGState << /Op << /OP true /OPM 1 >> /FillOnly << /op true >> \
                     /Mode0 << /OPM 0 >> >> /XObject << /Inner 9 0 R >> >>"
                ),
            )),
        ),
        (5, E::Used(pdf.stream_obj(5, "", page.as_bytes()))),
        (6, E::Used(pdf.stream_obj(6, "/N 4", b"profile"))),
        (7, E::Used(pdf.stream_obj(7, "/N 3", b"profile"))),
        (8, E::Used(pdf.obj(8, "[/ICCBased 6 0 R]"))),
        (
            9,
            E::Used(pdf.stream_obj(
                9,
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources 4 0 R",
                form.as_bytes(),
            )),
        ),
    ];
    pdf.classic(&entries, "/Size 10 /Root 1 0 R");
    let facts = collect(&pdf.bytes, FactKind::CmykOverprint)
        .cmyk_overprint
        .unwrap();
    assert!(facts.completeness.is_complete(), "{:?}", facts.completeness);
    facts
        .observations
        .iter()
        .map(|o| {
            assert_eq!(o.fact.profile.num, 6);
            (
                o.fact.context.clone(),
                o.fact.stroke,
                o.fact.overprint,
                o.fact.mode,
            )
        })
        .collect()
}

const PAGE: ContentContext = ContentContext::Page { index: 0 };

#[test]
fn painted_sides_carry_their_overprint_flag_and_the_mode() {
    assert_eq!(
        facts(
            "/Cmyk cs /Op gs 0 0 1 1 re f /Cmyk CS 0 0 m 1 1 l S \
             /Rgb cs /Ix CS 0 0 1 1 re B",
            "",
            ""
        ),
        vec![(PAGE, false, true, 1), (PAGE, true, true, 1),]
    );
    // /op alone covers the fill side; selecting without painting is not
    // a use; q/Q restores the state.
    assert_eq!(
        facts(
            "q /FillOnly gs /Cmyk CS /Cmyk cs Q 0 0 1 1 re f \
             /Cmyk cs /Cmyk CS /FillOnly gs 0 0 1 1 re B",
            "",
            ""
        ),
        vec![(PAGE, false, true, 0), (PAGE, true, false, 0)]
    );
    // Text paints by rendering mode; mode 3 paints nothing.
    assert_eq!(
        facts(
            "/Cmyk cs /Op gs BT 3 Tr (a) Tj ET BT 0 Tr (a) Tj ET",
            "",
            ""
        ),
        vec![(PAGE, false, true, 1)]
    );
}

#[test]
fn device_cmyk_counts_through_the_default_colour_space() {
    assert_eq!(
        facts(
            "/Op gs 0 0 0 1 k 0 0 1 1 re f",
            "",
            "/DefaultCMYK [/ICCBased 6 0 R]"
        ),
        vec![(PAGE, false, true, 1)]
    );
    assert!(facts("/Op gs 0 0 0 1 k 0 0 1 1 re f", "", "").is_empty());
}

#[test]
fn forms_inherit_the_state_they_are_painted_in() {
    // The form selects nothing and paints in the page's state.
    assert_eq!(
        facts("/Cmyk cs /Op gs /Inner Do", "0 0 1 1 re f", ""),
        vec![(ContentContext::Form, false, true, 1)]
    );
    // Painted twice in different states: both are reported; its own
    // /OPM 0 overrides the inherited mode.
    assert_eq!(
        facts(
            "/Cmyk cs /Inner Do /Op gs /Inner Do",
            "/Mode0 gs 0 0 1 1 re f",
            ""
        ),
        vec![
            (ContentContext::Form, false, false, 0),
            (ContentContext::Form, false, true, 0),
        ]
    );
}
