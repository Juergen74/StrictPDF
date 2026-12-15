//! Page transparency, as veraPDF's containsTransparency decides it.

#![allow(clippy::unwrap_used)]

mod common;

use common::collect;
use strictpdf_verification::FactKind;
use test_pdf::{E, Pdf, zero};

/// One page per content stream, all sharing resources 3 0 R; page 0 also
/// carries an annotation whose appearance is `appearance`.
fn pages(contents: &[&str], appearance: &str) -> Vec<(bool, bool)> {
    let mut pdf = Pdf::new();
    let kids: Vec<String> = (0..contents.len())
        .map(|i| format!("{} 0 R", 20 + 2 * i))
        .collect();
    let mut entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(
                2,
                &format!(
                    "<< /Type /Pages /Kids [{}] /Count {} >>",
                    kids.join(" "),
                    contents.len()
                ),
            )),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                "<< /ExtGState << /Half << /ca 0.5 >> /HalfStroke << /CA 0.5 >> \
                 /Multiply << /BM /Multiply >> /NoMask << /SMask /None >> >> \
                 /XObject << /Group 4 0 R /Plain 5 0 R /Masked 6 0 R >> \
                 /Pattern << /Tile 7 0 R >> >>",
            )),
        ),
        (
            4,
            E::Used(pdf.stream_obj(
                4,
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] \
                 /Group << /S /Transparency >>",
                b"0 0 1 1 re f",
            )),
        ),
        (
            5,
            E::Used(pdf.stream_obj(
                5,
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources 3 0 R",
                b"/HalfStroke gs 0 0 1 1 re f",
            )),
        ),
        (
            6,
            E::Used(pdf.stream_obj(
                6,
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 \
                 /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 8 0 R",
                b"\x00",
            )),
        ),
        (
            7,
            E::Used(pdf.stream_obj(
                7,
                "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 1 1] \
                 /XStep 1 /YStep 1 /Resources 3 0 R",
                b"/Half gs 0 0 1 1 re f",
            )),
        ),
        (
            8,
            E::Used(pdf.stream_obj(
                8,
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 \
                 /ColorSpace /DeviceGray /BitsPerComponent 8",
                b"\x00",
            )),
        ),
        (
            9,
            E::Used(pdf.stream_obj(9, "/BBox [0 0 1 1] /Resources 3 0 R", appearance.as_bytes())),
        ),
        (
            10,
            E::Used(pdf.obj(
                10,
                "<< /Type /Annot /Subtype /Square /Rect [0 0 1 1] /F 4 /AP << /N 9 0 R >> >>",
            )),
        ),
    ];
    for (i, content) in contents.iter().enumerate() {
        let page = 20 + 2 * u32::try_from(i).unwrap();
        let extra = if i == 0 {
            " /Annots [10 0 R] /Group << /S /Transparency /CS /DeviceRGB >>"
        } else {
            ""
        };
        entries.push((
            page,
            E::Used(pdf.obj(
                page,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources 3 0 R \
                     /Contents {} 0 R{extra} >>",
                    page + 1
                ),
            )),
        ));
        entries.push((
            page + 1,
            E::Used(pdf.stream_obj(page + 1, "", content.as_bytes())),
        ));
    }
    let size = 20 + 2 * contents.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    let facts = collect(&pdf.bytes, FactKind::PageTransparency)
        .page_transparency
        .unwrap();
    assert!(facts.completeness.is_complete(), "{:?}", facts.completeness);
    facts
        .observations
        .iter()
        .map(|o| (o.fact.transparency, o.fact.group_colour_space))
        .collect()
}

#[test]
fn painting_operators_judge_the_state_they_run_in() {
    let found = pages(
        &[
            // A fill with non-stroking alpha 0.5.
            "/Half gs 0 0 1 1 re f",
            // A stroke does not use the non-stroking alpha; Q restores it.
            "q /Half gs Q 0 0 1 1 re f /Half gs 0 0 m 1 1 l S",
            // A blend mode counts for every painting operator.
            "/Multiply gs 0 0 m 1 1 l S",
            // SMask /None is not a soft mask; set but nothing painted.
            "/NoMask gs 0 0 1 1 re f /HalfStroke gs",
            // Text in mode 1 strokes, mode 3 paints nothing.
            "/HalfStroke gs BT 3 Tr (a) Tj ET",
            "/HalfStroke gs BT 1 Tr (a) Tj ET",
        ],
        "0 0 1 1 re f",
    );
    assert_eq!(
        found,
        vec![
            (true, true),
            (false, false),
            (true, false),
            (false, false),
            (false, false),
            (true, false),
        ]
    );
}

#[test]
fn what_is_painted_counts_and_what_is_only_named_does_not() {
    let found = pages(
        &[
            // Nothing painted: resources with transparency do not count.
            "0 0 1 1 re f",
            // A form with a transparency group.
            "/Group Do",
            // A form whose own content strokes with alpha only fills.
            "/Plain Do",
            // An image with a soft mask.
            "/Masked Do",
            // A tiling pattern with transparent content, used to fill.
            "/Pattern cs /Tile scn 0 0 1 1 re f",
            // The same pattern selected, then replaced before painting.
            "/Pattern cs /Tile scn 0 g 0 0 1 1 re f",
        ],
        "/Multiply gs 0 0 1 1 re f",
    );
    assert_eq!(
        found,
        vec![
            // The annotation's appearance blends.
            (true, true),
            (true, false),
            (false, false),
            (true, false),
            (true, false),
            (false, false),
        ]
    );
}

#[test]
fn a_page_without_contents_paints_nothing_and_is_decided() {
    let mut pdf = Pdf::new();
    let entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(
                2,
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /Resources << >> >>",
            )),
        ),
        (
            3,
            E::Used(pdf.obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] >>")),
        ),
    ];
    pdf.classic(&entries, "/Size 4 /Root 1 0 R");
    let transparency = collect(&pdf.bytes, FactKind::PageTransparency)
        .page_transparency
        .unwrap();
    assert!(transparency.completeness.is_complete());
    assert_eq!(transparency.observations.len(), 1);
    assert!(!transparency.observations[0].fact.transparency);
    let inherited = collect(&pdf.bytes, FactKind::InheritedResources)
        .inherited_resources
        .unwrap();
    assert!(inherited.completeness.is_complete(), "{inherited:?}");
    assert!(inherited.observations.is_empty());
}
