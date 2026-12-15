//! Output intent facts: subtype, profile identity and ICC header, and
//! `DestOutputProfileRef` (0.8 cases behind R-6.2.3-1 to -3).

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_core::{Completeness, IncompleteReason, ObjRef};
use strictpdf_verification::{FactKind, Facts, IntentSubtype, OutputIntentFact, OutputProfile};
use test_pdf::{E, Pdf, zero};

/// A minimal well-formed ICC profile.
fn icc(class: &[u8; 4], space: &[u8; 4], major: u8) -> Vec<u8> {
    let mut bytes = vec![0u8; 148];
    bytes[0..4].copy_from_slice(&148u32.to_be_bytes());
    bytes[8] = major;
    bytes[12..16].copy_from_slice(class);
    bytes[16..20].copy_from_slice(space);
    bytes[20..24].copy_from_slice(b"XYZ ");
    bytes[36..40].copy_from_slice(b"acsp");
    bytes[128..132].copy_from_slice(&1u32.to_be_bytes());
    bytes[132..136].copy_from_slice(b"desc");
    bytes[136..140].copy_from_slice(&144u32.to_be_bytes());
    bytes[140..144].copy_from_slice(&4u32.to_be_bytes());
    bytes
}

enum O<'a> {
    D(&'a str),
    S(&'a str, Vec<u8>),
}

/// Catalog with `catalog` added, an empty page tree, objects from 3 on.
fn file(catalog: &str, objects: Vec<O<'_>>) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let mut entries = vec![
        zero(),
        (
            1,
            E::Used(pdf.obj(1, &format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"))),
        ),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>")),
        ),
    ];
    for (i, object) in objects.into_iter().enumerate() {
        let number = u32::try_from(i).unwrap() + 3;
        let at = match object {
            O::D(body) => pdf.obj(number, body),
            O::S(dict, data) => pdf.stream_obj(number, dict, &data),
        };
        entries.push((number, E::Used(at)));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    pdf.bytes
}

fn intents(bytes: &[u8]) -> Facts<OutputIntentFact> {
    collect(bytes, FactKind::OutputIntents)
        .output_intents
        .unwrap()
}

fn facts(bytes: &[u8]) -> Vec<OutputIntentFact> {
    let found = intents(bytes);
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    found.observations.into_iter().map(|o| o.fact).collect()
}

fn r(num: u32) -> ObjRef {
    ObjRef { num, generation: 0 }
}

#[test]
fn no_output_intents_is_an_empty_complete_family() {
    assert!(facts(&file("", vec![])).is_empty());
    assert!(facts(&file("/OutputIntents null", vec![])).is_empty());
}

#[test]
fn intents_with_profiles_are_read() {
    let bytes = file(
        "/OutputIntents [3 0 R << /Type /OutputIntent /S /GTS_PDFX /DestOutputProfile 4 0 R \
         /DestOutputProfileRef << /URLs [] >> >>]",
        vec![
            O::D("<< /Type /OutputIntent /S /GTS_PDFA1 /DestOutputProfile 4 0 R >>"),
            O::S("/N 3", icc(b"mntr", b"RGB ", 2)),
        ],
    );
    let found = facts(&bytes);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].subtype, IntentSubtype::Name(b"GTS_PDFA1".to_vec()));
    assert!(!found[0].profile_ref);
    let Some(OutputProfile::Stream { reference, header }) = &found[0].profile else {
        panic!("{:?}", found[0].profile);
    };
    assert_eq!(*reference, r(4));
    assert_eq!(
        (header.device_class, header.colour_space),
        (*b"mntr", *b"RGB ")
    );
    assert_eq!(found[1].index, 1);
    assert!(found[1].profile_ref);
    assert_eq!(found[1].subtype, IntentSubtype::Name(b"GTS_PDFX".to_vec()));
}

#[test]
fn profiles_that_are_not_indirect_streams() {
    let bytes = file(
        "/OutputIntents [<< /S /GTS_PDFA1 /DestOutputProfile << /N 3 >> >> \
         << /S /GTS_PDFA1 /DestOutputProfile 3 0 R >> << /S 5 >>]",
        vec![O::D("<< /N 3 >>")],
    );
    let found = facts(&bytes);
    assert_eq!(found[0].profile, Some(OutputProfile::NotIndirectStream));
    assert_eq!(found[1].profile, Some(OutputProfile::NotIndirectStream));
    assert_eq!(found[2].subtype, IntentSubtype::Malformed);
    assert_eq!(found[2].profile, None);
}

#[test]
fn unreadable_profiles_are_facts_and_bad_headers_are_unknown() {
    let intent = "/OutputIntents [<< /S /GTS_PDFA1 /DestOutputProfile 3 0 R >>]";
    // Shorter than an ICC header, or data that does not decode: no
    // header field can be read, as veraPDF's ICCProfile has none.
    for data in [
        O::S("/N 1", b"not an ICC profile".to_vec()),
        O::S("/N 1 /Filter /FlateDecode", b"not zlib data".to_vec()),
        O::S("/N 1 /Filter /LZWDecode", vec![0x80]),
    ] {
        let found = facts(&file(intent, vec![data]));
        assert!(
            matches!(
                found[0].profile,
                Some(OutputProfile::Unreadable { reference, .. }) if reference == r(3)
            ),
            "{:?}",
            found[0].profile
        );
    }
    // A full header that is malformed stays unknown.
    let mut broken = icc(b"mntr", b"RGB ", 2);
    broken[36..40].copy_from_slice(b"xxxx");
    let found = intents(&file(intent, vec![O::S("/N 3", broken)]));
    assert!(found.observations.is_empty());
    assert!(matches!(
        found.completeness,
        Completeness::Incomplete(IncompleteReason::Malformed { .. })
    ));

    let unsupported = file(intent, vec![O::S("/N 1 /Filter /JBIG2Decode", vec![0x80])]);
    assert!(!intents(&unsupported).completeness.is_complete());
}

#[test]
fn a_catalog_entry_that_is_not_an_array_is_unknown() {
    assert!(
        !intents(&file("/OutputIntents 3", vec![]))
            .completeness
            .is_complete()
    );
}
