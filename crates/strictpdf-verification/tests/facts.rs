//! Facts for the M2 vertical slice: header, file identifier, Catalog
//! metadata. Re-expresses the 0.8 cases behind R-6.1.2-1, R-6.1.3-1 and
//! R-6.6.2.1-1 as facts, without any pass/fail.

// Helpers outside #[test] functions are test code too.
#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{Completeness, IncompleteReason, ObjRef, RevisionId, WorkBudget};
use strictpdf_document::{Document, NullCause, OpenOptions, RevisionPolicy};
use strictpdf_parser::{StructureLimits, build_inventory};
use strictpdf_verification::{
    CatalogMetadataFact, EvidenceRequest, EvidenceSet, FactKind, FileId, HeaderFact, Verifier,
};
use test_pdf::{E, Pdf, last_xref_offset, simple};

fn all() -> EvidenceRequest {
    EvidenceRequest::of(FactKind::FileHeader)
        .with(FactKind::FileIdentifier)
        .with(FactKind::CatalogMetadata)
}

fn collect(bytes: &[u8]) -> EvidenceSet {
    let mut budget = WorkBudget::unlimited();
    match build_inventory(
        bytes,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    ) {
        Ok(inventory) => {
            let document = Document::open(
                bytes,
                &inventory,
                RevisionPolicy::Latest,
                OpenOptions::default(),
            )
            .unwrap();
            Verifier::new(bytes, Ok(&document)).collect(&all(), &mut budget)
        }
        Err(_) => Verifier::new(
            bytes,
            Err(IncompleteReason::Unsupported {
                feature: "no inventory",
            }),
        )
        .collect(&all(), &mut budget),
    }
}

fn header(bytes: &[u8]) -> Option<HeaderFact> {
    let facts = collect(bytes).header.unwrap();
    facts.observations.first().map(|o| o.fact)
}

fn file_id(pdf: &Pdf) -> FileId {
    collect(&pdf.bytes).file_id.unwrap().observations[0]
        .fact
        .id
        .clone()
}

fn metadata(pdf: &Pdf) -> CatalogMetadataFact {
    collect(&pdf.bytes).catalog_metadata.unwrap().observations[0]
        .fact
        .clone()
}

#[test]
fn only_requested_facts_are_collected() {
    let pdf = simple("", &[], "");
    let inventory = build_inventory(
        &pdf.bytes,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap();
    let document = Document::open(
        &pdf.bytes,
        &inventory,
        RevisionPolicy::Latest,
        OpenOptions::default(),
    )
    .unwrap();
    let set = Verifier::new(&pdf.bytes, Ok(&document)).collect(
        &EvidenceRequest::of(FactKind::FileHeader),
        &mut WorkBudget::unlimited(),
    );
    assert!(set.header.is_some());
    assert!(set.file_id.is_none() && set.catalog_metadata.is_none());
}

#[test]
fn header_facts_come_from_the_bytes_alone() {
    let declared = |major, minor, line_ends| {
        Some(HeaderFact::Declared {
            major,
            minor,
            line_ends,
        })
    };
    assert_eq!(header(&simple("", &[], "").bytes), declared(1, 7, true));
    assert_eq!(header(b"%PDF-2.0\r\n%"), declared(2, 0, true));
    assert_eq!(header(b"%PDF-1.4 \n"), declared(1, 4, false));
    assert_eq!(header(b" %PDF-1.4\n"), Some(HeaderFact::NotAtStart));
    assert_eq!(header(b"%PDF-x.4\n"), Some(HeaderFact::NotAtStart));
    assert_eq!(header(b"GIF89a"), Some(HeaderFact::NotAtStart));
    // A file cut inside the header: unknown, not a verdict.
    for cut in [&b""[..], b"%PD", b"%PDF-1.", b"%PDF-1.4"] {
        let facts = collect(cut).header.unwrap();
        assert!(facts.observations.is_empty(), "{cut:?}");
        assert!(!facts.completeness.is_complete());
    }
}

#[test]
fn header_is_known_even_when_the_document_is_not() {
    let mut pdf = simple("", &[], "");
    pdf.raw(b"junk");
    let set = collect(&pdf.bytes);
    assert!(set.header.unwrap().completeness.is_complete());
    assert_eq!(
        set.file_id.unwrap().completeness,
        Completeness::Incomplete(IncompleteReason::Unsupported {
            feature: "no inventory"
        })
    );
}

#[test]
fn file_identifier_shapes() {
    assert_eq!(
        file_id(&simple("", &[], "/ID [<0102> <0304>]")),
        FileId::Pair {
            first: vec![1, 2],
            second: vec![3, 4]
        }
    );
    assert_eq!(
        file_id(&simple("", &[], "/ID [<01> ()]")),
        FileId::Pair {
            first: vec![1],
            second: vec![]
        }
    );
    assert_eq!(
        file_id(&simple("", &[], "")),
        FileId::Absent { earlier: None }
    );
    for bad in ["/ID [<01>]", "/ID <01>", "/ID [<01> 5]", "/ID [<01> null]"] {
        assert_eq!(
            file_id(&simple("", &[], bad)),
            FileId::NotAPairOfStrings,
            "{bad}"
        );
    }
    // Indirect elements are read through, and reported as indirect.
    let pdf = simple("", &["(abc)"], "/ID [<01> 3 0 R]");
    let fact = collect(&pdf.bytes).file_id.unwrap().observations[0]
        .fact
        .clone();
    assert_eq!(fact.indirect, vec![ObjRef::new(3, 0)]);
    assert_eq!(
        fact.id,
        FileId::Pair {
            first: vec![1],
            second: b"abc".to_vec()
        }
    );
    // A reference to nothing is not a string.
    assert_eq!(
        file_id(&simple("", &[], "/ID [<01> 9 0 R]")),
        FileId::NotAPairOfStrings
    );
}

#[test]
fn file_identifier_is_read_from_the_last_trailer_only() {
    let mut pdf = simple("", &["<< >>"], "/ID [<01> <01>]");
    let prev = last_xref_offset(&pdf);
    let at = pdf.obj(3, "<< /Changed true >>");
    pdf.classic(
        &[(3, E::Used(at))],
        &format!("/Size 4 /Root 1 0 R /Prev {prev}"),
    );
    assert_eq!(
        file_id(&pdf),
        FileId::Absent {
            earlier: Some(RevisionId(0))
        }
    );
    let facts = collect(&pdf.bytes).file_id.unwrap();
    assert_eq!(facts.observations[0].fact.revision, RevisionId(1));
}

#[test]
fn catalog_metadata_shapes() {
    let stream = "stream:<x:xmpmeta/>";
    assert_eq!(
        metadata(&simple("/Metadata 3 0 R", &[stream], "")),
        CatalogMetadataFact::Stream {
            reference: ObjRef::new(3, 0)
        }
    );
    assert_eq!(metadata(&simple("", &[], "")), CatalogMetadataFact::Absent);
    assert!(matches!(
        metadata(&simple("/Metadata 9 0 R", &[], "")),
        CatalogMetadataFact::Null(NullCause::Missing { .. })
    ));
    assert_eq!(
        metadata(&simple("/Metadata null", &[], "")),
        CatalogMetadataFact::Null(NullCause::Explicit)
    );
    assert_eq!(
        metadata(&simple("/Metadata 3 0 R", &["<< /Type /Metadata >>"], "")),
        CatalogMetadataFact::NotAStream {
            reference: Some(ObjRef::new(3, 0))
        }
    );
    assert_eq!(
        metadata(&simple("/Metadata << >>", &[], "")),
        CatalogMetadataFact::NotAStream { reference: None }
    );
    // Provenance points at the stream object.
    let pdf = simple("/Metadata 3 0 R", &[stream], "");
    let facts = collect(&pdf.bytes).catalog_metadata.unwrap();
    let span = facts.observations[0].provenance.span.unwrap();
    assert!(pdf.bytes[span.start..].starts_with(b"3 0 obj"));
}

#[test]
fn budget_exhaustion_makes_facts_incomplete() {
    let pdf = simple("/Metadata 3 0 R", &["stream:x"], "/ID [<01> <02>]");
    let inventory = build_inventory(
        &pdf.bytes,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap();
    let document = Document::open(
        &pdf.bytes,
        &inventory,
        RevisionPolicy::Latest,
        OpenOptions::default(),
    )
    .unwrap();
    let mut tiny = WorkBudget::new(strictpdf_core::Limits::unlimited().with_work(3));
    let set = Verifier::new(&pdf.bytes, Ok(&document)).collect(&all(), &mut tiny);
    let metadata = set.catalog_metadata.unwrap();
    assert!(metadata.observations.is_empty());
    assert!(!metadata.completeness.is_complete());
    // The ID is a direct pair and needs no work.
    assert!(set.file_id.unwrap().completeness.is_complete());
}
