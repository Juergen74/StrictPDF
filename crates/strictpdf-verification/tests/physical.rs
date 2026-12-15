//! Physical facts: header comment, end of file, xref keyword lines, object
//! framing, object counts, encryption and the permanent file identifier.
//! Re-expresses the 0.8 cases behind R-6.1.2-2, R-6.1.3-2, R-6.1.3-3,
//! R-6.1.4-2, R-6.1.9-1 and R-6.1.13-7 as facts, without any pass/fail.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::{collect, collect_with};
use strictpdf_core::{Completeness, RevisionId, WorkBudget};
use strictpdf_verification::{
    EncryptionFact, Eol, EvidenceRequest, FactKind, Facts, HeaderCommentFact, ObjectFramingFact,
    PermanentIdChange, StructuralDefect,
};
use test_pdf::{E, Pdf, last_xref_offset, simple, zero};

fn only<T: Clone>(facts: Option<Facts<T>>) -> T {
    let facts = facts.unwrap();
    assert!(facts.completeness.is_complete());
    assert_eq!(facts.observations.len(), 1);
    facts.observations[0].fact.clone()
}

fn comment(bytes: &[u8]) -> Facts<HeaderCommentFact> {
    collect(bytes, FactKind::HeaderComment)
        .header_comment
        .unwrap()
}

#[test]
fn header_comment_is_read_after_the_header_eol() {
    let binary = HeaderCommentFact::Comment {
        bytes: [0xe2, 0xe3, 0xcf, 0xd3],
    };
    assert_eq!(
        comment(&simple("", &[], "").bytes).observations[0].fact,
        binary
    );
    assert_eq!(
        comment(b"%PDF-1.7\r\n%\xe2\xe3\xcf\xd3\r\n").observations[0].fact,
        binary
    );
    assert_eq!(
        comment(b"%PDF-1.7\r%\x80\x81\x82\x83\r").observations[0].fact,
        HeaderCommentFact::Comment {
            bytes: [0x80, 0x81, 0x82, 0x83]
        }
    );
    // Low bytes and a short comment line are reported as they are.
    assert_eq!(
        comment(b"%PDF-1.7\n%abcd\n").observations[0].fact,
        HeaderCommentFact::Comment { bytes: *b"abcd" }
    );
    assert_eq!(
        comment(b"%PDF-1.7\n%\xe2\xe3\n1 0 obj").observations[0].fact,
        HeaderCommentFact::Comment {
            bytes: [0xe2, 0xe3, b'\n', b'1']
        }
    );
    let none = comment(b"%PDF-1.7\n1 0 obj\n");
    assert_eq!(none.observations[0].fact, HeaderCommentFact::NoComment);
    assert_eq!(none.observations[0].provenance.span.unwrap().start, 9);
    // Never a scan: a blank line before the comment is "no comment".
    assert_eq!(
        comment(b"%PDF-1.7\n\n%\xe2\xe3\xcf\xd3\n").observations[0].fact,
        HeaderCommentFact::NoComment
    );
}

#[test]
fn header_comment_is_unknown_when_it_cannot_be_read() {
    for input in [
        &b"%PDF-1.7\n"[..],
        b"%PDF-1.7\n%\xe2\xe3",
        b"%PDF-1.7 \n%\xe2\xe3\xcf\xd3\n",
        b"GIF89a",
    ] {
        let facts = comment(input);
        assert!(facts.observations.is_empty(), "{input:?}");
        assert!(!facts.completeness.is_complete(), "{input:?}");
    }
}

fn file_end(bytes: &[u8]) -> strictpdf_verification::FileEndFact {
    only(collect(bytes, FactKind::FileEnd).file_end)
}

#[test]
fn file_end_counts_bytes_after_the_last_eof() {
    let base = simple("", &[], "");
    let with_tail = |tail: &[u8]| {
        let mut pdf = base.clone();
        let cut = pdf.bytes.len() - 1; // drop the writer's final LF
        pdf.bytes.truncate(cut);
        pdf.raw(tail);
        file_end(&pdf.bytes)
    };
    let fact = with_tail(b"");
    assert_eq!((fact.leading_eol, fact.extra_bytes()), (None, 0));
    assert_eq!(fact.eof.slice(&base.bytes), Some(&b"%%EOF"[..]));
    for (tail, eol, extra) in [
        (&b"\n"[..], Some(Eol::Lf), 0),
        (b"\r", Some(Eol::Cr), 0),
        (b"\r\n", Some(Eol::CrLf), 0),
        (b"\n\n", Some(Eol::Lf), 1),
        (b"\r\n\r\n", Some(Eol::CrLf), 2),
        (b" ", None, 1),
        (b"\n \t", Some(Eol::Lf), 2),
    ] {
        let fact = with_tail(tail);
        assert_eq!(
            (fact.leading_eol, fact.extra_bytes()),
            (eol, extra),
            "{tail:?}"
        );
    }
}

#[test]
fn file_end_provenance_points_at_the_extra_bytes() {
    let mut pdf = simple("", &[], "");
    pdf.raw(b"  ");
    let facts = collect(&pdf.bytes, FactKind::FileEnd).file_end.unwrap();
    let span = facts.observations[0].provenance.span.unwrap();
    assert_eq!(
        (span.start, span.end),
        (pdf.bytes.len() - 2, pdf.bytes.len())
    );
}

/// A one-revision file whose xref keyword line is followed by `separator`.
fn with_xref_separator(separator: &str) -> Vec<u8> {
    let pdf = simple("", &[], "");
    let at = pdf
        .bytes
        .windows(7)
        .rposition(|w| w == b"xref\n0 ")
        .unwrap();
    let mut bytes = pdf.bytes[..at + 4].to_vec();
    bytes.extend_from_slice(separator.as_bytes());
    // The section starts where it did, so startxref stays right.
    bytes.extend_from_slice(&pdf.bytes[at + 5..]);
    bytes
}

#[test]
fn xref_keyword_separators() {
    for (separator, single) in [
        ("\n", true),
        ("\r\n", true),
        ("\r", true),
        ("\n\n", false),
        ("\r\n\n", false),
    ] {
        let bytes = with_xref_separator(separator);
        let facts = collect(&bytes, FactKind::XrefKeywords)
            .xref_keywords
            .unwrap();
        assert!(facts.completeness.is_complete(), "{separator:?}");
        let fact = facts.observations[0].fact;
        assert_eq!(fact.is_single_eol(), single, "{separator:?}");
        assert_eq!(fact.separator.len(), separator.len());
    }
}

#[test]
fn xref_keywords_of_every_classic_revision_are_listed() {
    let mut pdf = simple("", &["<< >>"], "");
    let prev = last_xref_offset(&pdf);
    let at = pdf.obj(3, "<< /Changed true >>");
    pdf.classic(
        &[(3, E::Used(at))],
        &format!("/Size 4 /Root 1 0 R /Prev {prev}"),
    );
    let facts = collect(&pdf.bytes, FactKind::XrefKeywords)
        .xref_keywords
        .unwrap();
    let revisions: Vec<_> = facts.observations.iter().map(|o| o.fact.revision).collect();
    assert_eq!(revisions, [RevisionId(0), RevisionId(1)]);
}

#[test]
fn stream_only_files_have_no_xref_keywords() {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    pdf.xref_stream(
        3,
        &[zero(), (1, E::Used(catalog)), (2, E::Used(pages))],
        "/Size 4 /Root 1 0 R",
    );
    let facts = collect(&pdf.bytes, FactKind::XrefKeywords)
        .xref_keywords
        .unwrap();
    assert!(facts.completeness.is_complete());
    assert!(facts.observations.is_empty());
}

/// A file whose object 3 is written exactly as `object` (then a newline).
fn with_object(object: &str) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    let at = pdf.at();
    pdf.raw(object.as_bytes());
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

fn framing(object: &str) -> ObjectFramingFact {
    let bytes = with_object(object);
    let facts = collect(&bytes, FactKind::ObjectFraming)
        .object_framing
        .unwrap();
    assert!(facts.completeness.is_complete(), "{object:?}");
    facts
        .observations
        .iter()
        .find(|o| o.fact.object.num == 3)
        .unwrap()
        .fact
}

#[test]
fn object_framing_of_well_formed_objects() {
    for object in [
        "3 0 obj\n<< >>\nendobj",
        "3 0 obj\r\n<< >>\r\nendobj",
        "3 0 obj\r(x)\rendobj",
    ] {
        let fact = framing(object);
        assert_eq!(fact.first_irregularity(), None, "{object:?}");
    }
    // Every object of the file is listed, in file order.
    let bytes = with_object("3 0 obj\n<< >>\nendobj");
    let facts = collect(&bytes, FactKind::ObjectFraming)
        .object_framing
        .unwrap();
    let numbers: Vec<_> = facts
        .observations
        .iter()
        .map(|o| o.fact.object.num)
        .collect();
    assert_eq!(numbers, [1, 2, 3]);
}

#[test]
fn object_framing_irregularities() {
    let fact = framing("3  0 obj\n<< >>\nendobj");
    assert!(!fact.number_gap.single_whitespace);
    assert_eq!(fact.number_gap.span.len(), 2);
    let fact = framing("3 0\tobj\n<< >>\nendobj");
    // A tab is one white-space character.
    assert!(fact.generation_gap.single_whitespace);
    let fact = framing("3 0 %c\nobj\n<< >>\nendobj");
    assert!(!fact.generation_gap.single_whitespace);
    let fact = framing("3 0 obj << >>\nendobj");
    assert!(!fact.eol_after_obj && fact.eol_before_endobj);
    let fact = framing("3 0 obj\n<< >> endobj");
    assert!(!fact.eol_before_endobj && fact.eol_after_obj);
    let fact = framing("3 0 obj\n<< >>\nendobj %x");
    assert!(!fact.eol_after_endobj);
    // The irregularity's span is where it is.
    let bytes = with_object("3 0 obj << >>\nendobj");
    let facts = collect(&bytes, FactKind::ObjectFraming)
        .object_framing
        .unwrap();
    let o = facts
        .observations
        .iter()
        .find(|o| o.fact.object.num == 3)
        .unwrap();
    let span = o.provenance.span.unwrap();
    assert_eq!(&bytes[span.start..span.end], b" ");
    assert_eq!(&bytes[span.start - 3..span.start], b"obj");
}

#[test]
fn object_framing_eol_before_the_object() {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    pdf.bytes.pop(); // "endobj" directly followed by the next object
    pdf.raw(b" ");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    pdf.classic(
        &[zero(), (1, E::Used(catalog)), (2, E::Used(pages))],
        "/Size 3 /Root 1 0 R",
    );
    let facts = collect(&pdf.bytes, FactKind::ObjectFraming)
        .object_framing
        .unwrap();
    let [first, second] = &facts.observations[..] else {
        panic!("two objects expected");
    };
    assert!(!first.fact.eol_after_endobj);
    assert!(!second.fact.eol_before);
}

#[test]
fn object_framing_stops_cleanly_on_an_exhausted_budget() {
    let bytes = with_object("3 0 obj\n<< >>\nendobj");
    let mut budget = WorkBudget::new(strictpdf_core::Limits::unlimited().with_work(2));
    let facts = collect_with(
        &bytes,
        EvidenceRequest::of(FactKind::ObjectFraming),
        &mut budget,
    )
    .object_framing
    .unwrap();
    assert_eq!(facts.observations.len(), 2);
    assert!(!facts.completeness.is_complete());
}

#[test]
fn object_counts_of_the_effective_view() {
    let mut pdf = simple("", &["<< >>", "<< >>"], "");
    let prev = last_xref_offset(&pdf);
    // The update frees object 4 and adds object 5.
    let at = pdf.obj(5, "<< >>");
    pdf.classic(
        &[(4, E::Free(0, 1)), (5, E::Used(at))],
        &format!("/Size 6 /Root 1 0 R /Prev {prev}"),
    );
    let fact = only(collect(&pdf.bytes, FactKind::ObjectCount).object_count);
    assert_eq!((fact.in_use, fact.compressed, fact.free), (4, 0, 2));
    assert_eq!((fact.defined(), fact.highest), (4, 5));
    assert_eq!(fact.revision, RevisionId(1));
}

#[test]
fn object_counts_include_compressed_objects() {
    let mut pdf = Pdf::new();
    let objstm = pdf.object_stream(
        3,
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, "<< /Type /Pages /Kids [] /Count 0 >>"),
        ],
    );
    pdf.xref_stream(
        4,
        &[
            zero(),
            (1, E::Comp(3, 0)),
            (2, E::Comp(3, 1)),
            (3, E::Used(objstm)),
        ],
        "/Size 5 /Root 1 0 R",
    );
    let fact = only(collect(&pdf.bytes, FactKind::ObjectCount).object_count);
    assert_eq!((fact.in_use, fact.compressed, fact.free), (2, 2, 1));
}

fn encryption(trailer: &str) -> EncryptionFact {
    only(collect(&simple("", &["<< >>"], trailer).bytes, FactKind::Encryption).encryption)
}

#[test]
fn encryption_declarations() {
    assert_eq!(encryption(""), EncryptionFact::NotDeclared);
    assert_eq!(encryption("/Encrypt null"), EncryptionFact::NotDeclared);
    assert_eq!(
        encryption("/Encrypt 3 0 R"),
        EncryptionFact::Declared {
            revision: RevisionId(0)
        }
    );
    // Carried forward from an earlier trailer.
    let mut pdf = simple("", &["<< >>"], "/Encrypt << /Filter /Standard >>");
    let prev = last_xref_offset(&pdf);
    let at = pdf.obj(3, "<< >>");
    pdf.classic(
        &[(3, E::Used(at))],
        &format!("/Size 4 /Root 1 0 R /Prev {prev}"),
    );
    assert_eq!(
        only(collect(&pdf.bytes, FactKind::Encryption).encryption),
        EncryptionFact::Declared {
            revision: RevisionId(0)
        }
    );
}

/// A file with one update; `original` and `update` are added to the two
/// trailers, `extra` objects follow object 3.
fn updated(original: &str, update: &str, extra: &[&str]) -> Facts<PermanentIdChange> {
    let mut objects = vec!["<< >>"];
    objects.extend_from_slice(extra);
    let mut pdf = simple("", &objects, original);
    let prev = last_xref_offset(&pdf);
    let at = pdf.obj(3, "<< /Changed true >>");
    pdf.classic(
        &[(3, E::Used(at))],
        &format!(
            "/Size {} /Root 1 0 R /Prev {prev} {update}",
            3 + objects.len()
        ),
    );
    collect(&pdf.bytes, FactKind::FileIdHistory)
        .file_id_history
        .unwrap()
}

#[test]
fn permanent_identifier_unchanged() {
    let facts = updated("/ID [<01> <02>]", "/ID [<01> <03>]", &[]);
    assert_eq!(facts.completeness, Completeness::Complete);
    assert!(facts.observations.is_empty());
    // Revisions without an ID, or with a malformed one, are skipped.
    assert!(updated("/ID [<01> <02>]", "", &[]).observations.is_empty());
    assert!(
        updated("/ID [<01> <02>]", "/ID <01>", &[])
            .observations
            .is_empty()
    );
    assert!(updated("", "/ID [<01> <02>]", &[]).observations.is_empty());
}

#[test]
fn permanent_identifier_changed() {
    let facts = updated("/ID [<01> <02>]", "/ID [<0A> <03>]", &[]);
    assert!(facts.completeness.is_complete());
    assert_eq!(
        facts.observations[0].fact,
        PermanentIdChange {
            earlier: RevisionId(0),
            later: RevisionId(1),
            earlier_id: vec![1],
            later_id: vec![10],
        }
    );
    assert_eq!(
        facts.observations[0].provenance.revision,
        Some(RevisionId(1))
    );
}

#[test]
fn permanent_identifier_references_resolve_in_their_own_revision() {
    // Object 4 is <01> in the original and <0A> after the update. The
    // original trailer's `4 0 R` means <01>, which the update repeats.
    let mut pdf = simple("", &["<< >>", "<01>"], "/ID [4 0 R <02>]");
    let prev = last_xref_offset(&pdf);
    let at = pdf.obj(4, "<0A>");
    pdf.classic(
        &[(4, E::Used(at))],
        &format!("/Size 5 /Root 1 0 R /Prev {prev} /ID [<01> <03>]"),
    );
    let facts = collect(&pdf.bytes, FactKind::FileIdHistory)
        .file_id_history
        .unwrap();
    assert!(facts.completeness.is_complete());
    assert!(facts.observations.is_empty());
}

/// Replaces the first `from` in place; `to` has the same length, so every
/// offset stays valid.
fn patched(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let at = bytes.windows(from.len()).position(|w| w == from).unwrap();
    let mut bytes = bytes.to_vec();
    bytes[at..at + to.len()].copy_from_slice(to);
    bytes
}

#[test]
fn a_parse_stop_is_a_fact_only_when_iso_19005_names_its_defect() {
    let pdf = simple("/Metadata 3 0 R", &["stream:x"], "");
    let stop = |bytes: &[u8]| collect(bytes, FactKind::ParseStop).parse_stop.unwrap();
    // A file that parses has no stop.
    let none = stop(&pdf.bytes);
    assert!(none.completeness.is_complete());
    assert!(none.observations.is_empty());
    for (from, to, defect) in [
        (
            &b"stream\n"[..],
            &b"stream\r"[..],
            StructuralDefect::StreamKeywordEol,
        ),
        (
            b"\nendstream",
            b" endstream",
            StructuralDefect::EndstreamEol,
        ),
        (b"xref\n", b"xref ", StructuralDefect::XrefKeywordEol),
    ] {
        let facts = stop(&patched(&pdf.bytes, from, to));
        assert!(facts.completeness.is_complete());
        assert_eq!(facts.observations.len(), 1, "{defect:?}");
        assert_eq!(facts.observations[0].fact.defect, defect);
    }
    // A broken trailer is a problem, but not one ISO 19005 names.
    let other = stop(&patched(&pdf.bytes, b"trailer", b"trailex"));
    assert!(other.completeness.is_complete());
    assert!(other.observations.is_empty());
}
