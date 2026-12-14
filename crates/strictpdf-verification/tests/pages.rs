//! Page boundaries, inherited and own.

#![allow(clippy::unwrap_used)]

mod common;

use common::collect;
use strictpdf_verification::{FactKind, PageBox};
use test_pdf::{E, Pdf, zero};

#[test]
fn media_and_crop_boxes_are_inherited_the_others_are_not() {
    let mut pdf = Pdf::new();
    let entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(
                2,
                "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 612.0 792] \
                 /TrimBox [0 0 1 1] >>",
            )),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                "<< /Type /Page /Parent 2 0 R /CropBox 5 0 R /ArtBox [0 0 2] >>",
            )),
        ),
        (
            4,
            E::Used(pdf.obj(4, "<< /Type /Page /Parent 2 0 R /MediaBox /Bad >>")),
        ),
        (5, E::Used(pdf.obj(5, "[-1 -.50 +2 3]"))),
    ];
    pdf.classic(&entries, "/Size 6 /Root 1 0 R");
    let facts = collect(&pdf.bytes, FactKind::PageBoxes).page_boxes.unwrap();
    assert!(facts.completeness.is_complete(), "{:?}", facts.completeness);
    let found: Vec<_> = facts
        .observations
        .iter()
        .map(|o| (o.fact.page, o.fact.kind, o.fact.corners.clone()))
        .collect();
    let corners = |c: [&str; 4]| Some(c.map(str::to_owned));
    assert_eq!(
        found,
        vec![
            (0, PageBox::Media, corners(["0", "0", "612", "792"])),
            (0, PageBox::Crop, corners(["-1", "-0.5", "2", "3"])),
            (0, PageBox::Art, None),
        ]
    );
}
