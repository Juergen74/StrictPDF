//! File specification, embedded file, optional content and Catalog
//! feature facts (R-6.8 to R-6.11).

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_core::ObjRef;
use strictpdf_verification::{
    ConfigPosition, EmbeddedFileFact, EmbeddedFileParams, FactKind, Facts, FileSpecFact, NameEntry,
    OptionalContentConfigFact,
};
use test_pdf::{E, Pdf, zero};

/// Catalog (1) with `catalog` added, one page (3) with `page` added,
/// further objects from 4; a body starting with `stream ` is a stream
/// with the rest as its dictionary entries.
fn file(catalog: &str, page: &str, objects: &[&str]) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let mut entries = vec![
        zero(),
        (
            1,
            E::Used(pdf.obj(1, &format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"))),
        ),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                &format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] {page} >>"),
            )),
        ),
    ];
    for (i, body) in objects.iter().enumerate() {
        let number = u32::try_from(i).unwrap() + 4;
        let at = match body.strip_prefix("stream ") {
            Some(dict) => pdf.stream_obj(number, dict, b"data"),
            None => pdf.obj(number, body),
        };
        entries.push((number, E::Used(at)));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    pdf.bytes
}

fn facts<T>(found: Option<Facts<T>>) -> Vec<T> {
    let found = found.unwrap();
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    found.observations.into_iter().map(|o| o.fact).collect()
}

fn specs(bytes: &[u8]) -> Vec<FileSpecFact> {
    facts(collect(bytes, FactKind::FileSpecifications).file_specifications)
}

fn embedded(bytes: &[u8]) -> Vec<EmbeddedFileFact> {
    facts(collect(bytes, FactKind::EmbeddedFiles).embedded_files)
}

fn configs(bytes: &[u8]) -> Vec<OptionalContentConfigFact> {
    facts(collect(bytes, FactKind::OptionalContentConfigs).optional_content_configs)
}

fn r(num: u32) -> ObjRef {
    ObjRef { num, generation: 0 }
}

fn name(n: &str) -> NameEntry {
    NameEntry::Name(n.as_bytes().to_vec())
}

#[test]
fn a_plain_file_has_no_file_specifications() {
    let bytes = file("", "", &[]);
    assert!(specs(&bytes).is_empty());
    assert!(embedded(&bytes).is_empty());
    assert!(configs(&bytes).is_empty());
    let features = facts(collect(&bytes, FactKind::CatalogFeatures).catalog_features);
    assert!(!features[0].alternate_presentations && !features[0].requirements);
    assert!(facts(collect(&bytes, FactKind::PresentationSteps).presentation_steps).is_empty());
}

#[test]
fn file_specifications_are_found_anywhere_reachable() {
    let bytes = file(
        "/AF [4 0 R] /Names << /EmbeddedFiles << /Names [(a) 5 0 R (b) << /F (direct) >>] >> >>",
        "/Annots [<< /Subtype /FileAttachment /FS 6 0 R >>]",
        &[
            "<< /Type /Filespec /F (a.xml) /UF (a.xml) /EF << /F 7 0 R /UF 7 0 R >> /AFRelationship /Data >>",
            "<< /F (b.txt) /EF << /F 8 0 R >> >>",
            "<< /Type /Filespec /F 1 /AFRelationship (x) >>",
            "stream /Type /EmbeddedFile /Subtype /text#2Fxml /Params << /ModDate (D:20260101) >>",
            "stream /Type /EmbeddedFile",
            "<< /Type /Filespec /F (unreachable) >>",
        ],
    );
    let found = specs(&bytes);
    let summary: Vec<_> = found
        .iter()
        .map(|s| {
            (
                s.object,
                s.in_embedded_files,
                s.has_embedded_file,
                s.has_file_name,
                s.has_unicode_file_name,
                s.relationship.clone(),
                s.associated,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (None, true, false, true, false, NameEntry::Absent, false),
            (Some(r(4)), false, true, true, true, name("Data"), true),
            (
                Some(r(5)),
                true,
                true,
                true,
                false,
                NameEntry::Absent,
                false
            ),
            (
                Some(r(6)),
                false,
                false,
                false,
                false,
                NameEntry::Malformed,
                false
            ),
        ]
    );
    let files = embedded(&bytes);
    assert_eq!(
        files,
        vec![
            EmbeddedFileFact {
                stream: r(7),
                subtype: name("text/xml"),
                params: EmbeddedFileParams::ModDate,
            },
            EmbeddedFileFact {
                stream: r(8),
                subtype: NameEntry::Absent,
                params: EmbeddedFileParams::Absent,
            },
        ]
    );
}

#[test]
fn optional_content_configurations() {
    let bytes = file(
        "/OCProperties << /OCGs [4 0 R 5 0 R 6 0 R] /D << /Name (main) /Order [4 0 R [5 0 R]] >> /Configs [<< /Name (main) /AS [] >> << /Order [] >> 7] >>",
        "",
        &[
            "<< /Type /OCG /Name (a) >>",
            "<< /Type /OCG /Name (b) >>",
            "<< /Type /OCG >>",
        ],
    );
    let found = configs(&bytes);
    assert_eq!(found.len(), 3);
    assert_eq!(found[0].position, ConfigPosition::Default);
    assert_eq!(found[0].name, Some(b"main".to_vec()));
    assert!(!found[0].duplicate_name);
    // The unnamed group counts as "".
    assert_eq!(found[0].groups_not_in_order, vec![Vec::<u8>::new()]);
    assert_eq!(found[1].position, ConfigPosition::Alternate { index: 0 });
    assert!(found[1].duplicate_name);
    assert!(found[1].has_auto_state);
    assert!(found[1].groups_not_in_order.is_empty());
    assert_eq!(found[2].name, None);
    assert_eq!(found[2].groups_not_in_order.len(), 3);
}

#[test]
fn catalog_features_and_presentation_steps() {
    let bytes = file(
        "/Names << /AlternatePresentations << >> >> /Requirements [<< /S /EnableJavaScripts >>]",
        "/PresSteps << >>",
        &[],
    );
    let features = facts(collect(&bytes, FactKind::CatalogFeatures).catalog_features);
    assert!(features[0].alternate_presentations && features[0].requirements);
    let steps = facts(collect(&bytes, FactKind::PresentationSteps).presentation_steps);
    assert_eq!(steps[0].page, 0);
    // ISO 19005-3 §6.11 forbids the key, whatever its value; null is
    // the same as absent (ISO 32000-1 §7.3.9).
    let bytes = file("/Requirements 5", "", &[]);
    let features = facts(collect(&bytes, FactKind::CatalogFeatures).catalog_features);
    assert!(features[0].requirements);
    let bytes = file("/Requirements null", "", &[]);
    let features = facts(collect(&bytes, FactKind::CatalogFeatures).catalog_features);
    assert!(!features[0].requirements);
}

#[test]
fn embedded_file_params_are_classified() {
    let bytes = file(
        "/Names << /EmbeddedFiles << /Names [(a) 4 0 R] >> >>",
        "",
        &[
            "<< /F (a) /EF << /F 5 0 R /UF 6 0 R >> >>",
            "stream /Type /EmbeddedFile /Params << /Size 4 >>",
            "stream /Type /EmbeddedFile /Params << /ModDate 5 >>",
        ],
    );
    let params: Vec<_> = embedded(&bytes).into_iter().map(|f| f.params).collect();
    assert_eq!(
        params,
        vec![
            EmbeddedFileParams::NoModDate,
            EmbeddedFileParams::ModDateNotAString
        ]
    );
}
