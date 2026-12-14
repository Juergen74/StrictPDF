//! Structure type names of the logical structure tree.

#![allow(clippy::unwrap_used)]

mod common;

use common::collect;
use strictpdf_verification::{FactKind, StructureNameRole};
use test_pdf::{E, Pdf, zero};

#[test]
fn element_types_and_role_map_names_are_collected() {
    let mut pdf = Pdf::new();
    let entries = vec![
        zero(),
        (
            1,
            E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>")),
        ),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] >>")),
        ),
        (
            4,
            E::Used(pdf.obj(
                4,
                "<< /Type /StructTreeRoot /RoleMap << /Chapter /Sect /Odd 1 >> /K 5 0 R >>",
            )),
        ),
        // A document element whose kids are an element, a marked-content
        // reference, an integer, a dictionary of another type and a loop
        // back to itself.
        (
            5,
            E::Used(pdf.obj(
                5,
                "<< /S /Document /K [6 0 R << /Type /MCR /MCID 0 >> 0 \
                 << /Type /OBJR /S /Ignored >> 5 0 R] >>",
            )),
        ),
        (
            6,
            E::Used(pdf.obj(
                6,
                "<< /Type /StructElem /S /Chapter#E9 /K << /Type 7 /S /P >> >>",
            )),
        ),
    ];
    pdf.classic(&entries, "/Size 7 /Root 1 0 R");
    let facts = collect(&pdf.bytes, FactKind::StructureNames)
        .structure_names
        .unwrap();
    assert!(facts.completeness.is_complete(), "{:?}", facts.completeness);
    let found: Vec<_> = facts
        .observations
        .iter()
        .map(|o| (o.fact.role, o.fact.name.clone()))
        .collect();
    assert_eq!(
        found,
        vec![
            (StructureNameRole::RoleMapKey, b"Chapter".to_vec()),
            (StructureNameRole::RoleMapValue, b"Sect".to_vec()),
            (StructureNameRole::ElementType, b"Document".to_vec()),
            (StructureNameRole::ElementType, b"Chapter\xE9".to_vec()),
            (StructureNameRole::ElementType, b"P".to_vec()),
        ]
    );
}

#[test]
fn a_document_without_structure_has_no_names() {
    let mut pdf = Pdf::new();
    let entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>")),
        ),
    ];
    pdf.classic(&entries, "/Size 3 /Root 1 0 R");
    let facts = collect(&pdf.bytes, FactKind::StructureNames)
        .structure_names
        .unwrap();
    assert!(facts.completeness.is_complete());
    assert!(facts.observations.is_empty());
}
