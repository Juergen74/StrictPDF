//! Stream facts: delimiters, external-data keys and filters. Re-expresses
//! the 0.8 cases behind R-6.1.7.1-1 to -3 and R-6.1.7.2-1 as facts.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::{collect, collect_with};
use strictpdf_core::{ObjRef, RevisionId, WorkBudget};
use strictpdf_verification::{
    CryptFilterName, DeclaredFilters, Eol, EvidenceRequest, FactKind, Facts, StreamDeclarationFact,
    StreamFramingFact,
};
use test_pdf::{E, Pdf, last_xref_offset, simple, zero};

/// A file whose object 3 is written exactly as `object`, then a newline.
fn with_object(object: &[u8]) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    let at = pdf.at();
    pdf.raw(object);
    pdf.raw(b"\n");
    pdf.classic(
        &[
            zero(),
            (1, E::Used(catalog)),
            (2, E::Used(pages)),
            (3, E::Used(at)),
        ],
        "/Size 4 /Root 1 0 R",
    );
    pdf.bytes
}

fn framing_of(bytes: &[u8]) -> Facts<StreamFramingFact> {
    collect(bytes, FactKind::StreamFraming)
        .stream_framing
        .unwrap()
}

fn declarations_of(bytes: &[u8]) -> Facts<StreamDeclarationFact> {
    collect(bytes, FactKind::StreamDeclarations)
        .stream_declarations
        .unwrap()
}

fn framing(object: &[u8]) -> StreamFramingFact {
    let facts = framing_of(&with_object(object));
    assert!(facts.completeness.is_complete(), "{object:?}");
    assert_eq!(facts.observations.len(), 1);
    facts.observations[0].fact
}

fn declaration(object: &[u8]) -> StreamDeclarationFact {
    let facts = declarations_of(&with_object(object));
    assert!(facts.completeness.is_complete(), "{object:?}");
    facts.observations[0].fact.clone()
}

#[test]
fn stream_delimiters() {
    let fact = framing(b"3 0 obj\n<< /Length 3 >>\nstream\nabc\nendstream\nendobj");
    assert_eq!(fact.object, ObjRef::new(3, 0));
    assert_eq!(fact.keyword_eol, Eol::Lf);
    assert_eq!(fact.eol_after_data, Some(Eol::Lf));
    assert_eq!((fact.declared_length, fact.measured_length()), (3, 3));
    let fact = framing(b"3 0 obj\n<< /Length 3 >>\nstream\r\nabc\r\nendstream\nendobj");
    assert_eq!(fact.keyword_eol, Eol::CrLf);
    assert_eq!(fact.eol_after_data, Some(Eol::CrLf));
    assert_eq!(fact.measured_length(), 3);
    let fact = framing(b"3 0 obj\n<< /Length 3 >>\nstream\nabc\rendstream\nendobj");
    assert_eq!(fact.eol_after_data, Some(Eol::Cr));
}

#[test]
fn a_length_that_counts_the_final_eol_leaves_none_before_endstream() {
    // Isartor 6-1-7-t03: the LF before endstream is inside /Length.
    let fact = framing(b"3 0 obj\n<< /Length 4 >>\nstream\nabc\nendstream\nendobj");
    assert_eq!(fact.eol_after_data, None);
    assert_eq!(fact.eol_before_endstream, Some(Eol::Lf));
    assert_eq!(fact.measured_length(), 4);
    let fact = framing(b"3 0 obj\n<< /Length 3 >>\nstream\nabcendstream\nendobj");
    assert_eq!(
        (fact.eol_after_data, fact.eol_before_endstream),
        (None, None)
    );
}

#[test]
fn streams_of_every_revision_and_xref_streams_are_listed() {
    let mut pdf = simple("", &["stream:old"], "");
    let prev = last_xref_offset(&pdf);
    let at = pdf.stream_obj(3, "", b"new");
    pdf.classic(
        &[(3, E::Used(at))],
        &format!("/Size 4 /Root 1 0 R /Prev {prev}"),
    );
    let facts = framing_of(&pdf.bytes);
    let seen: Vec<_> = facts
        .observations
        .iter()
        .map(|o| (o.fact.object.num, o.fact.revision))
        .collect();
    assert_eq!(seen, [(3, RevisionId(0)), (3, RevisionId(1))]);

    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    pdf.xref_stream(
        3,
        &[zero(), (1, E::Used(catalog)), (2, E::Used(pages))],
        "/Size 4 /Root 1 0 R",
    );
    let facts = declarations_of(&pdf.bytes);
    assert_eq!(facts.observations.len(), 1);
    assert_eq!(facts.observations[0].fact.object.num, 3);
}

#[test]
fn external_data_keys() {
    let fact = declaration(b"3 0 obj\n<< /Length 0 /F (data.txt) >>\nstream\n\nendstream\nendobj");
    assert_eq!(fact.external.len(), 1);
    assert_eq!(fact.external[0].key, b"F");
    assert!(!fact.external[0].null);
    let fact = declaration(
        b"3 0 obj\n<< /Length 0 /FFilter null /FDecodeParms 9 0 R /FDecodeParams << >> >>\nstream\n\nendstream\nendobj",
    );
    let keys: Vec<_> = fact
        .external
        .iter()
        .map(|k| (k.key.as_slice(), k.null))
        .collect();
    assert_eq!(
        keys,
        [
            (&b"FFilter"[..], true),
            (b"FDecodeParms", true),
            (b"FDecodeParams", false)
        ]
    );
    assert!(
        declaration(b"3 0 obj\n<< /Length 0 >>\nstream\n\nendstream\nendobj")
            .external
            .is_empty()
    );
}

fn names(filters: &DeclaredFilters) -> Vec<(String, usize)> {
    let DeclaredFilters::Stages(stages) = filters else {
        panic!("{filters:?}");
    };
    stages
        .iter()
        .map(|s| (String::from_utf8_lossy(&s.name).into_owned(), s.index))
        .collect()
}

#[test]
fn declared_filters() {
    let fact = declaration(b"3 0 obj\n<< /Length 0 >>\nstream\n\nendstream\nendobj");
    assert!(names(&fact.filters).is_empty());
    let fact = declaration(
        b"3 0 obj\n<< /Length 0 /Filter [/ASCIIHexDecode /LZWDecode] >>\nstream\n\nendstream\nendobj",
    );
    assert_eq!(
        names(&fact.filters),
        [
            ("ASCIIHexDecode".to_string(), 0),
            ("LZWDecode".to_string(), 1)
        ]
    );
    let fact = declaration(b"3 0 obj\n<< /Length 0 /Filter 7 >>\nstream\n\nendstream\nendobj");
    assert!(matches!(fact.filters, DeclaredFilters::Malformed { .. }));
}

fn crypt(params: &str) -> Option<CryptFilterName> {
    let object =
        format!("3 0 obj\n<< /Length 0 /Filter /Crypt {params} >>\nstream\n\nendstream\nendobj");
    let fact = declaration(object.as_bytes());
    let DeclaredFilters::Stages(stages) = fact.filters else {
        panic!("not stages");
    };
    stages[0].crypt.clone()
}

#[test]
fn crypt_filter_names() {
    assert_eq!(crypt(""), Some(CryptFilterName::Default));
    assert_eq!(crypt("/DecodeParms << >>"), Some(CryptFilterName::Default));
    assert_eq!(
        crypt("/DecodeParms << /Name /Identity >>"),
        Some(CryptFilterName::Named(b"Identity".to_vec()))
    );
    assert_eq!(
        crypt("/DecodeParms << /Name /StdCF >>"),
        Some(CryptFilterName::Named(b"StdCF".to_vec()))
    );
    assert_eq!(
        crypt("/DecodeParms << /Name 3 >>"),
        Some(CryptFilterName::NotAName)
    );
}

#[test]
fn provenance_names_the_stream_and_its_revision() {
    let bytes = with_object(b"3 0 obj\n<< /Length 3 >>\nstream\nabc\nendstream\nendobj");
    let facts = declarations_of(&bytes);
    let provenance = facts.observations[0].provenance;
    assert_eq!(provenance.object, Some(ObjRef::new(3, 0)));
    assert_eq!(provenance.revision, Some(RevisionId(0)));
    let span = provenance.span.unwrap();
    assert_eq!(&bytes[span.start..span.end], b"<< /Length 3 >>");
}

#[test]
fn an_exhausted_budget_keeps_what_was_read() {
    let pdf = simple("", &["stream:a", "stream:b"], "");
    let mut budget = WorkBudget::new(strictpdf_core::Limits::unlimited().with_work(60));
    let set = collect_with(
        &pdf.bytes,
        EvidenceRequest::of(FactKind::StreamFraming).with(FactKind::StreamDeclarations),
        &mut budget,
    );
    let framing = set.stream_framing.unwrap();
    assert!(!framing.completeness.is_complete());
    assert!(framing.observations.len() < 2);
    assert_eq!(
        set.stream_declarations.unwrap().observations.len(),
        framing.observations.len()
    );
}
