//! Resource names taken from resources a stream does not own, as veraPDF's
//! `PDResourcesHandler` records them.

#![allow(clippy::unwrap_used)]

mod common;

use common::collect;
use strictpdf_verification::{ContentContext, FactKind};
use test_pdf::{E, Pdf, zero};

/// Page 0 takes `/Resources` from the Pages node; page 1 has its own (the
/// same dictionary, 3 0 R, named explicitly).
fn inherited(first: &str, second: &str) -> Vec<(ContentContext, String, String)> {
    let mut pdf = Pdf::new();
    let entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(
                2,
                "<< /Type /Pages /Kids [20 0 R 22 0 R] /Count 2 /Resources 3 0 R >>",
            )),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                "<< /Font << /F1 7 0 R >> /ColorSpace << /CS0 /DeviceGray >> \
                 /XObject << /Bare 5 0 R /Own 6 0 R >> >>",
            )),
        ),
        (
            5,
            E::Used(pdf.stream_obj(
                5,
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1]",
                b"BT /F1 1 Tf ET",
            )),
        ),
        (
            6,
            E::Used(pdf.stream_obj(
                6,
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] \
                 /Resources << /Font << /F2 7 0 R >> >>",
                b"BT /F2 1 Tf ET /CS0 cs",
            )),
        ),
        (
            7,
            E::Used(pdf.obj(7, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")),
        ),
        (
            20,
            E::Used(pdf.obj(
                20,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Contents 21 0 R >>",
            )),
        ),
        (21, E::Used(pdf.stream_obj(21, "", first.as_bytes()))),
        (
            22,
            E::Used(pdf.obj(
                22,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources 3 0 R \
                 /Contents 23 0 R >>",
            )),
        ),
        (23, E::Used(pdf.stream_obj(23, "", second.as_bytes()))),
    ];
    pdf.classic(&entries, "/Size 24 /Root 1 0 R");
    let facts = collect(&pdf.bytes, FactKind::InheritedResources)
        .inherited_resources
        .unwrap();
    assert!(facts.completeness.is_complete(), "{:?}", facts.completeness);
    let mut found: Vec<_> = facts
        .observations
        .iter()
        .map(|o| {
            (
                o.fact.context.clone(),
                String::from_utf8_lossy(&o.fact.category).into_owned(),
                String::from_utf8_lossy(&o.fact.name).into_owned(),
            )
        })
        .collect();
    found.sort_by(|a, b| (&a.1, &a.2).cmp(&(&b.1, &b.2)));
    found
}

fn fact(context: ContentContext, category: &str, name: &str) -> (ContentContext, String, String) {
    (context, category.to_owned(), name.to_owned())
}

#[test]
fn a_page_without_own_resources_inherits_every_name_it_uses() {
    // Device colour spaces and undefined names are not inherited.
    let found = inherited(
        "/CS0 cs /DeviceRGB cs BT /F1 1 Tf ET /Missing Do",
        "BT /F1 1 Tf ET /CS0 cs",
    );
    assert_eq!(
        found,
        vec![
            fact(ContentContext::Page { index: 0 }, "ColorSpace", "CS0"),
            fact(ContentContext::Page { index: 0 }, "Font", "F1"),
        ]
    );
}

#[test]
fn a_form_inherits_names_its_own_resources_lack() {
    // /Bare has no resources and uses the page's font; /Own defines its
    // font but takes /CS0 from the page.
    let found = inherited("", "/Bare Do /Own Do");
    assert_eq!(
        found,
        vec![
            fact(ContentContext::Form, "ColorSpace", "CS0"),
            fact(ContentContext::Form, "Font", "F1"),
        ]
    );
}

#[test]
fn explicit_resources_give_no_facts() {
    assert_eq!(inherited("", "BT /F1 1 Tf ET /CS0 cs 0 g"), vec![]);
}
