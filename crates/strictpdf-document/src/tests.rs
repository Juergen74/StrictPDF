//! Document tests. Behaviours ported from the 0.8 reference's
//! `effective_xref_tests`, `resolver_tests`, `effective_trailer_tests` and
//! `catalog_tests`, re-expressed against built fixtures.

use strictpdf_core::{
    BudgetKind, ByteSpan, IncompleteReason, Limits, ObjRef, RevisionId, WorkBudget,
};
use strictpdf_parser::{Inventory, StructureLimits, ValueKind, build_inventory};

use crate::{
    CatalogError, CatalogType, Deref, Document, Field, FreeListProblem, Location, NullCause,
    OpenError, OpenOptions, Resolution, RevisionPolicy,
};
use test_pdf::{E, Pdf, zero};

fn inventory(pdf: &Pdf) -> Inventory {
    build_inventory(
        &pdf.bytes,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap()
}

fn open<'a>(pdf: &'a Pdf, inventory: &'a Inventory, policy: RevisionPolicy) -> Document<'a> {
    Document::open(&pdf.bytes, inventory, policy, OpenOptions::default()).unwrap()
}

fn budget() -> WorkBudget {
    WorkBudget::unlimited()
}

fn r(num: u32) -> ObjRef {
    ObjRef::new(num, 0)
}

/// One classic revision: Catalog (1), Pages (2), Info (3).
fn original() -> (Pdf, [usize; 3]) {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    let info = pdf.obj(3, "<< /Producer (test) >>");
    pdf.classic(
        &[
            zero(),
            (1, E::Used(catalog)),
            (2, E::Used(pages)),
            (3, E::Used(info)),
        ],
        "/Size 4 /Root 1 0 R /Info 3 0 R /ID [<01> <01>]",
    );
    (pdf, [catalog, pages, info])
}

#[test]
fn resolves_direct_objects_with_file_provenance() {
    let (pdf, [catalog, ..]) = original();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    assert_eq!(doc.revision(), RevisionId(0));
    let Resolution::Object(object) = doc.resolve(r(1), &mut budget()) else {
        panic!("catalog did not resolve");
    };
    assert_eq!(object.origin.id, r(1));
    assert_eq!(object.origin.entry_revision, RevisionId(0));
    let Location::File { span, revision } = object.origin.location else {
        panic!("expected a file location");
    };
    assert_eq!(span.start, catalog);
    assert_eq!(revision, RevisionId(0));
    let provenance = object.origin.provenance();
    assert_eq!(provenance.span, Some(span));
    assert_eq!(provenance.object, Some(r(1)));
    assert!(object.body.as_dictionary().is_some());
    assert!(&pdf.bytes[object.body.span.start..].starts_with(b"<< /Type /Catalog"));
}

#[test]
fn free_missing_and_generation_mismatch_are_distinct() {
    let (pdf, _) = original();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let mut b = budget();
    assert_eq!(
        doc.resolve(ObjRef::new(0, 65535), &mut b),
        Resolution::Free {
            entry_revision: RevisionId(0)
        }
    );
    assert_eq!(doc.resolve(r(9), &mut b), Resolution::Missing);
    assert_eq!(
        doc.resolve(ObjRef::new(1, 1), &mut b),
        Resolution::GenerationMismatch {
            found: 0,
            entry_revision: RevisionId(0)
        }
    );
}

/// Original plus one classic update that redefines 3, frees 2 and adds 4.
fn updated() -> (Pdf, usize, usize) {
    let (mut pdf, _) = original();
    let info = pdf.obj(3, "<< /Producer (update) >>");
    let new = pdf.obj(4, "<< /New true >>");
    let prev = inv_xref_offset(&pdf);
    pdf.classic(
        &[(2, E::Free(0, 1)), (3, E::Used(info)), (4, E::Used(new))],
        &format!("/Size 5 /Root 1 0 R /Prev {prev}"),
    );
    (pdf, info, new)
}

/// The xref offset in the last footer of `pdf`.
fn inv_xref_offset(pdf: &Pdf) -> usize {
    let text = String::from_utf8_lossy(&pdf.bytes);
    let at = text.rfind("startxref\n").unwrap() + "startxref\n".len();
    text[at..].lines().next().unwrap().parse().unwrap()
}

#[test]
fn selected_revision_controls_definitions_and_free_entries() {
    let (pdf, info, _) = updated();
    let inv = inventory(&pdf);
    let latest = open(&pdf, &inv, RevisionPolicy::Latest);
    let first = open(&pdf, &inv, RevisionPolicy::Exact(RevisionId(0)));
    let mut b = budget();
    assert_eq!(latest.revision(), RevisionId(1));
    assert_eq!(latest.revision_count(), 2);

    let new = latest.resolve(r(3), &mut b);
    let new = new.object().unwrap();
    assert_eq!(new.origin.entry_revision, RevisionId(1));
    assert_eq!(new.origin.provenance().span.unwrap().start, info);
    let old = first.resolve(r(3), &mut b);
    assert_eq!(old.object().unwrap().origin.entry_revision, RevisionId(0));

    // Freed in the update: no fallback to the original definition.
    assert_eq!(
        latest.resolve(r(2), &mut b),
        Resolution::Free {
            entry_revision: RevisionId(1)
        }
    );
    assert!(first.resolve(r(2), &mut b).object().is_some());
    // Added in the update: unknown to the original revision.
    assert!(latest.resolve(r(4), &mut b).object().is_some());
    assert_eq!(first.resolve(r(4), &mut b), Resolution::Missing);
}

#[test]
fn inherited_definition_keeps_its_physical_revision() {
    let (pdf, _, _) = updated();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let catalog = doc.resolve(r(1), &mut budget());
    let origin = catalog.object().unwrap().origin;
    assert_eq!(origin.selected, RevisionId(1));
    assert_eq!(origin.entry_revision, RevisionId(0));
    assert_eq!(origin.provenance().revision, Some(RevisionId(0)));
}

#[test]
fn open_rejects_unknown_revisions_and_foreign_input() {
    let (pdf, _) = original();
    let inv = inventory(&pdf);
    assert_eq!(
        Document::open(
            &pdf.bytes,
            &inv,
            RevisionPolicy::Exact(RevisionId(1)),
            OpenOptions::default()
        )
        .unwrap_err(),
        OpenError::NoSuchRevision {
            requested: RevisionId(1),
            available: 1
        }
    );
    let mut longer = pdf.bytes.clone();
    longer.push(b'\n');
    assert_eq!(
        Document::open(
            &longer,
            &inv,
            RevisionPolicy::Latest,
            OpenOptions::default()
        )
        .unwrap_err(),
        OpenError::InputMismatch
    );
}

/// An xref-stream file whose Catalog (1) and Pages (2) are compressed in
/// object stream 3; xref stream is object 4.
fn compressed() -> (Pdf, usize) {
    let mut pdf = Pdf::new();
    let container = pdf.object_stream(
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
            (3, E::Used(container)),
        ],
        "/Size 5 /Root 1 0 R",
    );
    (pdf, container)
}

#[test]
fn compressed_members_carry_container_and_decoded_provenance() {
    let (pdf, container) = compressed();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let mut b = budget();
    let pages = doc.resolve(r(2), &mut b);
    let pages = pages.object().unwrap();
    let Location::Compressed {
        container: id,
        container_span,
        index,
        decoded,
        ..
    } = pages.origin.location
    else {
        panic!("expected a compressed location");
    };
    assert_eq!(id, r(3));
    assert_eq!(container_span.start, container);
    assert_eq!(index, 1);
    assert_eq!(pages.body.span.start, decoded.start);
    let provenance = pages.origin.provenance_of(pages.body.span);
    assert_eq!(provenance.span, Some(container_span));
    assert_eq!(provenance.decoded.unwrap().stream, r(3));
    assert_eq!(provenance.decoded.unwrap().span, pages.body.span);
    assert!(pages.stream.is_none());

    // Compressed objects have generation 0 only.
    assert_eq!(
        doc.resolve(ObjRef::new(2, 1), &mut b),
        Resolution::GenerationMismatch {
            found: 0,
            entry_revision: RevisionId(0)
        }
    );
}

#[test]
fn object_streams_are_decoded_once_and_held_against_the_retained_budget() {
    let (pdf, _) = compressed();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let mut b = budget();
    assert_eq!(b.retained().used(), 0);
    doc.resolve(r(1), &mut b).object().unwrap();
    let held = b.retained().used();
    assert!(held > 0);
    let work = b.remaining(BudgetKind::Work);
    doc.resolve(r(2), &mut b).object().unwrap();
    assert_eq!(b.retained().used(), held);
    // The second member costs far less than parsing the container again.
    assert!(work - b.remaining(BudgetKind::Work) < 64);
    drop(doc);
    assert_eq!(b.retained().used(), 0);
}

#[test]
fn compressed_member_defined_in_a_later_revision_resolves() {
    // 0.8 returned Incomplete for any compressed object outside revision 0.
    let (mut pdf, _) = original();
    let prev = inv_xref_offset(&pdf);
    let container = pdf.object_stream(5, &[(3, "<< /Producer (compressed update) >>")]);
    pdf.xref_stream(
        6,
        &[(3, E::Comp(5, 0)), (5, E::Used(container))],
        &format!("/Size 7 /Root 1 0 R /Prev {prev}"),
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let info = doc.resolve(r(3), &mut budget());
    let info = info.object().unwrap();
    assert_eq!(info.origin.entry_revision, RevisionId(1));
    let Location::Compressed {
        container_revision, ..
    } = info.origin.location
    else {
        panic!("expected a compressed location");
    };
    assert_eq!(container_revision, RevisionId(1));
    let first = open(&pdf, &inv, RevisionPolicy::Exact(RevisionId(0)));
    let Location::File { .. } = first
        .resolve(r(3), &mut budget())
        .object()
        .unwrap()
        .origin
        .location
    else {
        panic!("revision 0 has the uncompressed definition");
    };
}

#[test]
fn budget_exhaustion_is_incomplete_and_never_a_result() {
    let (pdf, _) = original();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let mut tiny = WorkBudget::new(Limits::unlimited().with_work(5));
    assert_eq!(
        doc.resolve(r(1), &mut tiny),
        Resolution::Incomplete(IncompleteReason::BudgetExhausted {
            resource: BudgetKind::Work
        })
    );

    let (pdf, _) = compressed();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let mut no_retain = WorkBudget::new(Limits::unlimited().with_retained_bytes(4));
    assert_eq!(
        doc.resolve(r(1), &mut no_retain),
        Resolution::Incomplete(IncompleteReason::BudgetExhausted {
            resource: BudgetKind::RetainedBytes
        })
    );
    // A failed attempt is not cached; with budget, the same document works.
    assert!(doc.resolve(r(1), &mut budget()).object().is_some());
}

/// Objects for dereferencing: 5 -> 6 -> dict, 7 -> 8 -> 7, 9 is null,
/// 10 is a dictionary with references to all of them.
fn chains() -> Pdf {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    let five = pdf.obj(5, "6 0 R");
    let six = pdf.obj(6, "<< /Leaf true >>");
    let seven = pdf.obj(7, "8 0 R");
    let eight = pdf.obj(8, "7 0 R");
    let nine = pdf.obj(9, "null");
    let ten = pdf.obj(
        10,
        "<< /Chain 5 0 R /Cycle 7 0 R /Null 9 0 R /Missing 20 0 R /Stale 6 3 R \
         /Direct 42 /Dup 1 /Dup 2 /Explicit null >>",
    );
    pdf.classic(
        &[
            zero(),
            (1, E::Used(catalog)),
            (2, E::Used(pages)),
            (5, E::Used(five)),
            (6, E::Used(six)),
            (7, E::Used(seven)),
            (8, E::Used(eight)),
            (9, E::Used(nine)),
            (10, E::Used(ten)),
            (3, E::Free(4, 1)),
            (4, E::Free(0, 1)),
        ],
        "/Size 11 /Root 1 0 R",
    );
    pdf
}

#[test]
fn deref_follows_chains_and_maps_dangling_references_to_null() {
    let pdf = chains();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let mut b = budget();
    let holder = doc.resolve(r(10), &mut b);
    let dict = holder.object().unwrap().body.as_dictionary().unwrap();

    let Field::Present(_, Deref::Value(chain)) = doc.field(dict, b"Chain", &mut b) else {
        panic!("chain did not resolve");
    };
    assert_eq!(chain.object().unwrap().origin.id, r(6));
    assert!(chain.value().as_dictionary().is_some());

    assert!(matches!(
        doc.field(dict, b"Cycle", &mut b),
        Field::Present(_, Deref::Incomplete(IncompleteReason::Unresolvable { .. }))
    ));
    assert!(matches!(
        doc.field(dict, b"Null", &mut b),
        Field::Present(_, Deref::Null(NullCause::Explicit))
    ));
    assert!(matches!(
        doc.field(dict, b"Missing", &mut b),
        Field::Present(_, Deref::Null(NullCause::Missing { reference })) if reference == r(20)
    ));
    assert!(matches!(
        doc.field(dict, b"Stale", &mut b),
        Field::Present(
            _,
            Deref::Null(NullCause::GenerationMismatch { found: 0, .. })
        )
    ));
    let direct = doc.field(dict, b"Direct", &mut b);
    assert!(matches!(
        direct.value().map(|v| &v.kind),
        Some(ValueKind::Integer(_))
    ));
    assert!(matches!(
        doc.field(dict, b"Dup", &mut b),
        Field::Duplicate(..)
    ));
    assert!(doc.field(dict, b"Explicit", &mut b).is_absent_or_null());
    assert_eq!(doc.field(dict, b"Nope", &mut b), Field::Absent);
}

#[test]
fn trailer_entries_are_carried_forward_with_their_revision() {
    let (pdf, _, _) = updated();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let trailer = doc.trailer();
    // The update repeats Root and Size but omits Info and ID.
    assert_eq!(trailer.root.entry().unwrap().revision, RevisionId(1));
    assert_eq!(trailer.size.entry().unwrap().revision, RevisionId(1));
    assert_eq!(trailer.info.entry().unwrap().revision, RevisionId(0));
    assert_eq!(trailer.id.entry().unwrap().revision, RevisionId(0));
    assert!(trailer.encrypt.is_absent());
    assert!(!doc.is_encrypted());
}

#[test]
fn encrypt_in_the_effective_trailer_marks_the_document_encrypted() {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    let encrypt = pdf.obj(3, "<< /Filter /Standard >>");
    pdf.classic(
        &[
            zero(),
            (1, E::Used(catalog)),
            (2, E::Used(pages)),
            (3, E::Used(encrypt)),
        ],
        "/Size 4 /Root 1 0 R /Encrypt 3 0 R",
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    assert!(doc.is_encrypted());
    assert_eq!(
        doc.trailer().encrypt.value().and_then(|v| v.as_reference()),
        Some(r(3))
    );
}

#[test]
fn catalog_accepts_indirect_type_and_reports_wrong_types_without_failing() {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type 3 0 R /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    let name = pdf.obj(3, "/Catalog");
    pdf.classic(
        &[
            zero(),
            (1, E::Used(catalog)),
            (2, E::Used(pages)),
            (3, E::Used(name)),
        ],
        "/Size 4 /Root 1 0 R",
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let found = doc.catalog(&mut budget()).unwrap();
    assert_eq!(found.kind, CatalogType::Catalog);
    assert_eq!(found.reference, r(1));
    assert!(found.dictionary().get(b"Pages").unique().is_some());

    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Pages /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    pdf.classic(
        &[zero(), (1, E::Used(catalog)), (2, E::Used(pages))],
        "/Size 3 /Root 1 0 R",
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    assert_eq!(
        doc.catalog(&mut budget()).unwrap().kind,
        CatalogType::OtherName(b"Pages".to_vec())
    );
}

#[test]
fn catalog_requires_a_dictionary_that_root_really_points_to() {
    let mut pdf = Pdf::new();
    let catalog = pdf.stream_obj(1, "/Type /Catalog", b"data");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    pdf.classic(
        &[zero(), (1, E::Used(catalog)), (2, E::Used(pages))],
        "/Size 3 /Root 1 0 R",
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    assert!(matches!(
        doc.catalog(&mut budget()),
        Err(CatalogError::NotADictionary(origin)) if origin.id == r(1)
    ));

    // An update frees the Catalog: no fallback to the original one.
    let (mut pdf, _) = original();
    let prev = inv_xref_offset(&pdf);
    pdf.classic(
        &[(1, E::Free(0, 1))],
        &format!("/Size 4 /Root 1 0 R /Prev {prev}"),
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    assert!(matches!(
        doc.catalog(&mut budget()),
        Err(CatalogError::RootNull(NullCause::Free { .. }))
    ));
    let first = open(&pdf, &inv, RevisionPolicy::Exact(RevisionId(0)));
    assert!(first.catalog(&mut budget()).is_ok());
}

#[test]
fn compressed_catalog_resolves() {
    let (pdf, _) = compressed();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let catalog = doc.catalog(&mut budget()).unwrap();
    assert_eq!(catalog.kind, CatalogType::Catalog);
    assert!(matches!(
        catalog.object.origin.location,
        Location::Compressed { index: 0, .. }
    ));
}

#[test]
fn free_list_pointers_must_lead_to_free_entries() {
    let pdf = chains();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let check = doc.check_free_list(&mut budget());
    assert!(check.completeness.is_complete());
    assert!(check.problems.is_empty(), "{:?}", check.problems);

    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    let extra = pdf.obj(5, "<< >>");
    pdf.classic(
        &[
            (0, E::Free(2, 65535)),
            (1, E::Used(catalog)),
            (2, E::Used(pages)),
            (3, E::Free(4, 1)),
            (5, E::Used(extra)),
        ],
        "/Size 6 /Root 1 0 R",
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv, RevisionPolicy::Latest);
    let check = doc.check_free_list(&mut budget());
    assert!(matches!(
        check.problems.as_slice(),
        [
            FreeListProblem::TargetInUse { target: 2, .. },
            FreeListProblem::TargetMissing { target: 4, .. }
        ]
    ));
    let mut tiny = WorkBudget::new(Limits::unlimited().with_work(2));
    assert!(!doc.check_free_list(&mut tiny).completeness.is_complete());
}

#[test]
fn spans_from_the_document_stay_inside_the_input() {
    for pdf in [original().0, updated().0, compressed().0, chains()] {
        let inv = inventory(&pdf);
        let doc = open(&pdf, &inv, RevisionPolicy::Latest);
        let mut b = budget();
        for entry in doc.entries(&mut b).unwrap().values() {
            if let Resolution::Object(object) = doc.resolve(entry.id(), &mut b) {
                let span = object.origin.provenance().span.unwrap();
                assert!(span.slice(&pdf.bytes).is_some());
                assert!(ByteSpan::new(span.start, span.end).is_some());
            }
        }
    }
}

#[test]
fn at_revision_opens_the_same_file_at_another_revision() {
    let mut pdf = test_pdf::simple("", &["<< >>"], "");
    let prev = test_pdf::last_xref_offset(&pdf);
    let at = pdf.obj(3, "<< /Changed true >>");
    pdf.classic(
        &[(3, test_pdf::E::Used(at))],
        &format!("/Size 4 /Root 1 0 R /Prev {prev}"),
    );
    let inventory = strictpdf_parser::build_inventory(
        &pdf.bytes,
        Default::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap();
    let latest = Document::open(
        &pdf.bytes,
        &inventory,
        RevisionPolicy::Latest,
        OpenOptions::default(),
    )
    .unwrap();
    let first = latest.at_revision(strictpdf_core::RevisionId(0)).unwrap();
    assert_eq!(first.revision(), strictpdf_core::RevisionId(0));
    assert!(latest.at_revision(strictpdf_core::RevisionId(2)).is_err());
}
