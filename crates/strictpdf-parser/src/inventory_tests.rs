//! Revision chain and physical inventory tests. The reference covered these
//! through its whole-file inspector (`whole_file.rs`, `xref_stream_tests.rs`
//! revision cases); fixtures here are built with a small writer instead of
//! hand-counted offsets.

use std::io::Write;

use strictpdf_core::{BudgetKind, Limits, ObjRef, WorkBudget};

use crate::{
    EntryKind, Inventory, ObjectRole, RegionKind, Section, StructureLimits, SyntaxError,
    SyntaxErrorKind as Kind, build_inventory, parse_revisions,
};

#[derive(Clone, Copy)]
enum E {
    Free(u64, u16),
    Used(usize),
    UsedGen(usize, u16),
    Comp(u32, u64),
}

struct Pdf {
    bytes: Vec<u8>,
}

impl Pdf {
    fn new() -> Self {
        Self {
            bytes: b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec(),
        }
    }

    fn at(&self) -> usize {
        self.bytes.len()
    }

    fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.bytes.extend_from_slice(bytes);
        self
    }

    fn obj(&mut self, number: u32, body: &str) -> usize {
        self.obj_gen(number, 0, body)
    }

    fn obj_gen(&mut self, number: u32, generation: u16, body: &str) -> usize {
        let at = self.at();
        self.raw(format!("{number} {generation} obj\n{body}\nendobj\n").as_bytes());
        at
    }

    fn stream_obj(&mut self, number: u32, dict: &str, data: &[u8]) -> usize {
        let at = self.at();
        self.raw(
            format!(
                "{number} 0 obj\n<< {dict} /Length {} >>\nstream\n",
                data.len()
            )
            .as_bytes(),
        );
        self.raw(data);
        self.raw(b"\nendstream\nendobj\n");
        at
    }

    /// A classic section and footer. Returns the xref offset.
    fn classic(&mut self, entries: &[(u32, E)], trailer: &str) -> usize {
        let at = self.at();
        let mut sorted = entries.to_vec();
        sorted.sort_by_key(|e| e.0);
        self.raw(b"xref\n");
        let mut i = 0;
        while i < sorted.len() {
            let mut j = i + 1;
            while j < sorted.len() && sorted[j].0 == sorted[j - 1].0 + 1 {
                j += 1;
            }
            self.raw(format!("{} {}\n", sorted[i].0, j - i).as_bytes());
            for (_, entry) in &sorted[i..j] {
                let line = match *entry {
                    E::Free(next, generation) => format!("{next:010} {generation:05} f \n"),
                    E::Used(offset) => format!("{offset:010} 00000 n \n"),
                    E::UsedGen(offset, generation) => format!("{offset:010} {generation:05} n \n"),
                    E::Comp(..) => panic!("classic tables have no compressed entries"),
                };
                self.raw(line.as_bytes());
            }
            i = j;
        }
        self.raw(format!("trailer\n<< {trailer} >>\nstartxref\n{at}\n%%EOF\n").as_bytes());
        at
    }

    /// An xref stream object `number` (its own entry is added) and footer.
    fn xref_stream(&mut self, number: u32, entries: &[(u32, E)], dict: &str) -> usize {
        self.xref_stream_listing(number, entries, dict, true)
    }

    /// An xref stream that lists itself or not.
    fn xref_stream_listing(
        &mut self,
        number: u32,
        entries: &[(u32, E)],
        dict: &str,
        list_self: bool,
    ) -> usize {
        let at = self.at();
        let mut sorted = entries.to_vec();
        if list_self {
            sorted.push((number, E::Used(at)));
        }
        sorted.sort_by_key(|e| e.0);
        let mut index = Vec::new();
        let mut data = Vec::new();
        let mut i = 0;
        while i < sorted.len() {
            let mut j = i + 1;
            while j < sorted.len() && sorted[j].0 == sorted[j - 1].0 + 1 {
                j += 1;
            }
            index.push(format!("{} {}", sorted[i].0, j - i));
            i = j;
        }
        for (_, entry) in &sorted {
            let (kind, a, b) = match *entry {
                E::Free(next, generation) => (0u8, next as u32, generation),
                E::Used(offset) => (1, offset as u32, 0),
                E::UsedGen(offset, generation) => (1, offset as u32, generation),
                E::Comp(stream, index) => (2, stream, index as u16),
            };
            data.push(kind);
            data.extend(a.to_be_bytes());
            data.extend(b.to_be_bytes());
        }
        self.stream_obj(
            number,
            &format!("/Type /XRef /W [1 4 2] /Index [{}] {dict}", index.join(" ")),
            &data,
        );
        self.raw(format!("startxref\n{at}\n%%EOF\n").as_bytes());
        at
    }
}

fn inventory(pdf: &Pdf) -> Result<Inventory, SyntaxError> {
    build_inventory(
        &pdf.bytes,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
}

fn expect_error(pdf: &Pdf, kind: Kind, detail: &str) -> SyntaxError {
    let error = inventory(pdf).unwrap_err();
    assert_eq!(error.kind, kind, "{error}");
    assert!(error.detail.contains(detail), "{error}");
    error
}

fn zero() -> (u32, E) {
    (0, E::Free(0, 65535))
}

/// One classic revision: a catalog and a page tree.
fn original() -> (Pdf, usize, usize, usize) {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    let xref = pdf.classic(
        &[zero(), (1, E::Used(catalog)), (2, E::Used(pages))],
        "/Size 3 /Root 1 0 R",
    );
    (pdf, catalog, pages, xref)
}

fn assert_covers(inventory: &Inventory, len: usize) {
    let mut end = 0;
    for region in &inventory.regions {
        assert_eq!(region.span.start, end, "{:?}", inventory.regions);
        end = region.span.end;
    }
    assert_eq!(end, len);
}

#[test]
fn single_classic_revision_is_fully_owned() {
    let (pdf, catalog, pages, xref) = original();
    let inventory = inventory(&pdf).unwrap();
    assert_covers(&inventory, pdf.bytes.len());
    assert_eq!(inventory.header.minor, 7);
    assert_eq!(inventory.revisions.len(), 1);
    let revision = &inventory.revisions[0];
    assert_eq!(revision.section_offset(), xref);
    assert_eq!(revision.span.start, 0);
    assert_eq!(revision.span.end, pdf.bytes.len());
    let kinds: Vec<RegionKind> = inventory.regions.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [
            RegionKind::Header,
            RegionKind::Whitespace,
            RegionKind::Comment,
            RegionKind::Whitespace,
            RegionKind::Object,
            RegionKind::Whitespace,
            RegionKind::Object,
            RegionKind::Whitespace,
            RegionKind::XrefTable,
            RegionKind::Trailer,
            RegionKind::Whitespace,
            RegionKind::Footer,
            RegionKind::Whitespace,
        ]
    );
    let starts: Vec<usize> = inventory.objects.iter().map(|o| o.span.start).collect();
    assert_eq!(starts, [catalog, pages]);
    assert_eq!(inventory.object_at(pages).unwrap().id, ObjRef::new(2, 0));
    assert!(inventory.object_at(pages + 1).is_none());
    assert_eq!(
        inventory.entry(1).unwrap().1.kind,
        EntryKind::InUse { offset: catalog }
    );
}

#[test]
fn incremental_classic_update_supersedes_entries() {
    let (mut pdf, catalog, _, first_xref) = original();
    let updated = pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 /Updated true >>");
    let added = pdf.obj(3, "(new)");
    pdf.classic(
        &[(2, E::Used(updated)), (3, E::Used(added))],
        &format!("/Size 4 /Root 1 0 R /Prev {first_xref}"),
    );
    let inventory = inventory(&pdf).unwrap();
    assert_covers(&inventory, pdf.bytes.len());
    assert_eq!(inventory.revisions.len(), 2);
    let (old, new) = (&inventory.revisions[0], &inventory.revisions[1]);
    assert_eq!(new.prev, Some(first_xref));
    assert_eq!(old.span.end, new.span.start);
    assert_eq!(old.span.end, old.footer.eof.end);
    assert_eq!(inventory.entry(2).unwrap().0, 1);
    assert_eq!(inventory.entry_as_of(0, 2).unwrap().0, 0);
    assert_eq!(
        inventory.entry(1).unwrap().1.kind,
        EntryKind::InUse { offset: catalog }
    );
    assert!(inventory.entry_as_of(0, 3).is_none());
    assert_eq!(inventory.objects.len(), 4);
    assert_eq!(inventory.objects[2].revision, 1);
    assert!(
        inventory
            .regions
            .iter()
            .any(|r| r.revision == 1 && r.kind == RegionKind::Footer)
    );
}

#[test]
fn an_xref_stream_need_not_list_itself() {
    // Seen in veraPDF corpus files: `/Index [0 2]`, the stream is object 2
    // and `/Size 3` counts it.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    let at = pdf.xref_stream_listing(
        2,
        &[zero(), (1, E::Used(catalog))],
        "/Size 3 /Root 1 0 R",
        false,
    );
    let inv = inventory(&pdf).unwrap();
    assert_covers(&inv, pdf.bytes.len());
    assert_eq!(inv.object_at(at).unwrap().role, ObjectRole::XrefStream);
    // Size must still be one more than the highest number, the stream's
    // own included.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.xref_stream_listing(
        2,
        &[zero(), (1, E::Used(catalog))],
        "/Size 2 /Root 1 0 R",
        false,
    );
    expect_error(&pdf, Kind::InvalidSize, "highest object");
}

#[test]
fn xref_stream_revisions_and_mixed_chains() {
    // Stream-only file.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    let first = pdf.xref_stream(2, &[zero(), (1, E::Used(catalog))], "/Size 3 /Root 1 0 R");
    let inv = inventory(&pdf).unwrap();
    assert_covers(&inv, pdf.bytes.len());
    assert!(matches!(inv.revisions[0].section, Section::Stream(_)));
    assert_eq!(inv.object_at(first).unwrap().role, ObjectRole::XrefStream);

    // Stream update on top of it.
    let page = pdf.obj(3, "<< /Type /Page >>");
    pdf.xref_stream(
        4,
        &[(3, E::Used(page))],
        &format!("/Size 5 /Root 1 0 R /Prev {first}"),
    );
    let inv = inventory(&pdf).unwrap();
    assert_covers(&inv, pdf.bytes.len());
    assert_eq!(inv.revisions.len(), 2);
    assert_eq!(inv.revisions[1].prev, Some(first));

    // Classic original, stream update.
    let (mut pdf, _, _, xref) = original();
    let page = pdf.obj(3, "<< /Type /Page >>");
    pdf.xref_stream(
        4,
        &[(3, E::Used(page))],
        &format!("/Size 5 /Root 1 0 R /Prev {xref}"),
    );
    let inv = inventory(&pdf).unwrap();
    assert!(matches!(inv.revisions[0].section, Section::Classic(_)));
    assert!(matches!(inv.revisions[1].section, Section::Stream(_)));

    // Stream original, classic update.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    let first = pdf.xref_stream(2, &[zero(), (1, E::Used(catalog))], "/Size 3 /Root 1 0 R");
    let page = pdf.obj(3, "<< /Type /Page >>");
    pdf.classic(
        &[(3, E::Used(page))],
        &format!("/Size 4 /Root 1 0 R /Prev {first}"),
    );
    assert_eq!(inventory(&pdf).unwrap().revisions.len(), 2);
}

fn objstm(header: &str, body: &str) -> (String, Vec<u8>) {
    let mut data = header.as_bytes().to_vec();
    data.extend_from_slice(body.as_bytes());
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&data).unwrap();
    (
        format!(
            "/Type /ObjStm /N 2 /First {} /Filter /FlateDecode",
            header.len()
        ),
        encoder.finish().unwrap(),
    )
}

#[test]
fn compressed_entries_are_confirmed_in_their_object_stream() {
    let build = |index_of_4: u64, number_in_stream: u32| {
        let mut pdf = Pdf::new();
        let catalog = pdf.obj(1, "<< /Type /Catalog >>");
        let header = format!("{number_in_stream} 0 5 7 ");
        let (dict, data) = objstm(&header, "(four) [5]");
        let container = pdf.stream_obj(3, &dict, &data);
        pdf.xref_stream(
            2,
            &[
                zero(),
                (1, E::Used(catalog)),
                (3, E::Used(container)),
                (4, E::Comp(3, index_of_4)),
                (5, E::Comp(3, 1)),
            ],
            "/Size 6 /Root 1 0 R",
        );
        pdf
    };
    let pdf = build(0, 4);
    let inv = inventory(&pdf).unwrap();
    assert_covers(&inv, pdf.bytes.len());
    assert_eq!(inv.compressed.len(), 2);
    let four = &inv.compressed[0];
    assert_eq!(four.id, ObjRef::new(4, 0));
    assert_eq!(four.container, ObjRef::new(3, 0));
    assert_eq!(four.index, 0);
    assert_eq!(four.member.number, 4);
    let container = inv.objects.iter().find(|o| o.id.num == 3).unwrap();
    assert_eq!(container.role, ObjectRole::ObjectStream);

    expect_error(&build(1, 4), Kind::InvalidXrefEntry, "does not hold");
    expect_error(&build(0, 7), Kind::InvalidXrefEntry, "does not hold");
    expect_error(&build(2, 4), Kind::InvalidXrefEntry, "does not hold");

    // The container must be an in-use object stream.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.xref_stream(
        2,
        &[zero(), (1, E::Used(catalog)), (3, E::Comp(1, 0))],
        "/Size 4 /Root 1 0 R",
    );
    expect_error(&pdf, Kind::InvalidXrefEntry, "not an object stream");
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.xref_stream(
        2,
        &[
            zero(),
            (1, E::Used(catalog)),
            (3, E::Free(0, 1)),
            (4, E::Comp(3, 0)),
        ],
        "/Size 5 /Root 1 0 R",
    );
    expect_error(&pdf, Kind::InvalidXrefEntry, "not an in-use object");
}

#[test]
fn indirect_stream_lengths_are_resolved_through_the_xref() {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    let stream = pdf.at();
    pdf.raw(b"2 0 obj\n<< /Length 3 0 R >>\nstream\nhello\nendstream\nendobj\n");
    let length = pdf.obj(3, "5");
    pdf.classic(
        &[
            zero(),
            (1, E::Used(catalog)),
            (2, E::Used(stream)),
            (3, E::Used(length)),
        ],
        "/Size 4 /Root 1 0 R",
    );
    let inv = inventory(&pdf).unwrap();
    let object = inv.object_at(stream).unwrap();
    assert_eq!(object.stream_data.unwrap().len(), 5);
    // Re-parsing an inventoried object resolves its length the same way.
    let parsed = inv
        .parse_object(&pdf.bytes, object, StructureLimits::default())
        .unwrap();
    assert_eq!(parsed.span, object.span);
    assert_eq!(parsed.stream.unwrap().data, object.stream_data.unwrap());
    // An object the inventory does not hold at that offset is refused.
    let mut moved = *object;
    moved.id = ObjRef::new(1, 0);
    assert_eq!(
        inv.parse_object(&pdf.bytes, &moved, StructureLimits::default())
            .unwrap_err()
            .kind,
        Kind::ObjectNumberMismatch
    );

    // A wrong length value is a boundary error, not a guess.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    let stream = pdf.at();
    pdf.raw(b"2 0 obj\n<< /Length 3 0 R >>\nstream\nhello\nendstream\nendobj\n");
    let length = pdf.obj(3, "4");
    pdf.classic(
        &[
            zero(),
            (1, E::Used(catalog)),
            (2, E::Used(stream)),
            (3, E::Used(length)),
        ],
        "/Size 4 /Root 1 0 R",
    );
    assert!(inventory(&pdf).is_err());

    // A length target that is not indexed stays unresolved.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    let stream = pdf.at();
    pdf.raw(b"2 0 obj\n<< /Length 9 0 R >>\nstream\nhello\nendstream\nendobj\n");
    pdf.classic(
        &[zero(), (1, E::Used(catalog)), (2, E::Used(stream))],
        "/Size 3 /Root 1 0 R",
    );
    let error = expect_error(&pdf, Kind::UnsupportedSyntax, "could not be resolved");
    assert!(error.is_inconclusive());
}

#[test]
fn unowned_bytes_are_never_accepted() {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.raw(b"garbage\n");
    pdf.classic(&[zero(), (1, E::Used(catalog))], "/Size 2 /Root 1 0 R");
    let error = expect_error(&pdf, Kind::UnownedBytes, "not white space");
    assert!(error.is_inconclusive());

    // An object no entry points to is unowned too.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.obj(2, "(orphan)");
    pdf.classic(&[zero(), (1, E::Used(catalog))], "/Size 2 /Root 1 0 R");
    expect_error(&pdf, Kind::UnownedBytes, "");

    // Trailing bytes after the final %%EOF.
    let (mut pdf, ..) = original();
    pdf.raw(b"junk");
    assert!(inventory(&pdf).is_err());
    let (mut pdf, ..) = original();
    pdf.raw(b"\r\n  \n");
    assert_covers(&inventory(&pdf).unwrap(), pdf.bytes.len());

    // A comment that runs straight into an object.
    let mut pdf = Pdf::new();
    pdf.raw(b"% comment ");
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.classic(&[zero(), (1, E::Used(catalog))], "/Size 2 /Root 1 0 R");
    assert!(inventory(&pdf).is_err());
}

#[test]
fn entries_must_match_their_objects_and_revision() {
    let (pdf, ..) = original();
    let mut changed = pdf.bytes.clone();
    let at = changed.windows(7).position(|w| w == b"2 0 obj").unwrap();
    changed[at] = b'7';
    let error = build_inventory(
        &changed,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap_err();
    assert_eq!(error.kind, Kind::ObjectNumberMismatch);

    let mut pdf = Pdf::new();
    let catalog = pdf.obj_gen(1, 0, "<< /Type /Catalog >>");
    pdf.classic(
        &[zero(), (1, E::UsedGen(catalog, 1))],
        "/Size 2 /Root 1 0 R",
    );
    expect_error(&pdf, Kind::GenerationMismatch, "generation");

    // Two entries at one offset.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.classic(
        &[zero(), (1, E::Used(catalog)), (2, E::Used(catalog))],
        "/Size 3 /Root 1 0 R",
    );
    expect_error(&pdf, Kind::InvalidObjectOffset, "same offset");

    // An update entry pointing into the original revision.
    let (mut pdf, catalog, _, xref) = original();
    pdf.classic(
        &[(3, E::Used(catalog))],
        &format!("/Size 4 /Root 1 0 R /Prev {xref}"),
    );
    expect_error(&pdf, Kind::UnsupportedSyntax, "outside the revision");

    // An object starting inside another.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog /Inner (2 0 obj\n1\nendobj\n) >>");
    let inner = catalog
        + pdf.bytes[catalog..]
            .windows(7)
            .position(|w| w == b"2 0 obj")
            .unwrap();
    pdf.classic(
        &[zero(), (1, E::Used(catalog)), (2, E::Used(inner))],
        "/Size 3 /Root 1 0 R",
    );
    expect_error(&pdf, Kind::OverlappingStructure, "inside another");
}

#[test]
fn trailers_must_agree_with_the_object_range() {
    let (mut pdf, _, _, xref) = original();
    let added = pdf.obj(3, "(new)");
    pdf.classic(
        &[(3, E::Used(added))],
        &format!("/Size 9 /Root 1 0 R /Prev {xref}"),
    );
    expect_error(&pdf, Kind::InvalidSize, "highest object");

    let (mut pdf, _, _, xref) = original();
    let added = pdf.obj(3, "(new)");
    pdf.classic(&[(3, E::Used(added))], &format!("/Size 4 /Prev {xref}"));
    expect_error(&pdf, Kind::InvalidRoot, "Root");

    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.xref_stream(2, &[(1, E::Used(catalog))], "/Size 3 /Root 1 0 R");
    expect_error(&pdf, Kind::InvalidFreeEntry, "object 0");

    // Classic-section problems are fatal for the inventory.
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.classic(
        &[zero(), (1, E::Used(catalog))],
        "/Size 2 /Root 1 0 R /Root 1 0 R",
    );
    expect_error(&pdf, Kind::DuplicateTrailerKey, "duplicate");
}

#[test]
fn revision_links_are_strict() {
    let (mut pdf, _, _, xref) = original();
    let added = pdf.obj(3, "(new)");
    pdf.classic(
        &[(3, E::Used(added))],
        &format!("/Size 4 /Root 1 0 R /Prev {}", xref + 1),
    );
    assert!(inventory(&pdf).is_err());

    let (mut pdf, _, _, _) = original();
    let added = pdf.obj(3, "(new)");
    let own = pdf.at();
    pdf.classic(
        &[(3, E::Used(added))],
        &format!("/Size 4 /Root 1 0 R /Prev {own}"),
    );
    let error = expect_error(&pdf, Kind::UnsupportedSyntax, "earlier section");
    assert!(error.is_inconclusive());

    for prev in ["-1", "/Name", "1 0 R"] {
        let (mut pdf, ..) = original();
        let added = pdf.obj(3, "(new)");
        pdf.classic(
            &[(3, E::Used(added))],
            &format!("/Size 4 /Root 1 0 R /Prev {prev}"),
        );
        expect_error(&pdf, Kind::InvalidTrailer, "Prev");
    }

    // The revision limit.
    let (mut pdf, _, _, xref) = original();
    let added = pdf.obj(3, "(new)");
    pdf.classic(
        &[(3, E::Used(added))],
        &format!("/Size 4 /Root 1 0 R /Prev {xref}"),
    );
    let limits = StructureLimits {
        revisions: 1,
        ..StructureLimits::default()
    };
    let error = parse_revisions(&pdf.bytes, limits, &mut WorkBudget::unlimited()).unwrap_err();
    assert_eq!(error.kind, Kind::ResourceLimit);
    assert_eq!(
        parse_revisions(
            &pdf.bytes,
            StructureLimits::default(),
            &mut WorkBudget::unlimited()
        )
        .unwrap()
        .len(),
        2
    );
}

#[test]
fn hybrid_files_use_the_companion_stream() {
    let mut pdf = Pdf::new();
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    let header = "4 0 5 7 ";
    let (dict, data) = objstm(header, "(four) [5]");
    let container = pdf.stream_obj(3, &dict, &data);
    // Companion stream: lists only the compressed objects, no Root, and is
    // itself indexed by the classic table.
    let companion = pdf.at();
    let mut rows = Vec::new();
    for (stream, index) in [(3u32, 0u16), (3, 1)] {
        rows.push(2u8);
        rows.extend(stream.to_be_bytes());
        rows.extend(index.to_be_bytes());
    }
    pdf.stream_obj(6, "/Type /XRef /Size 7 /W [1 4 2] /Index [4 2]", &rows);
    pdf.classic(
        &[
            zero(),
            (1, E::Used(catalog)),
            (2, E::Free(0, 1)),
            (3, E::Used(container)),
            (6, E::Used(companion)),
        ],
        &format!("/Size 7 /Root 1 0 R /XRefStm {companion}"),
    );
    let inv = inventory(&pdf).unwrap();
    assert_covers(&inv, pdf.bytes.len());
    let revision = &inv.revisions[0];
    assert!(revision.companion.is_some());
    assert_eq!(inv.compressed.len(), 2);
    assert_eq!(
        inv.entry(5).unwrap().1.kind,
        EntryKind::Compressed {
            stream: 3,
            index: 1
        }
    );
    assert_eq!(
        inv.object_at(companion).unwrap().role,
        ObjectRole::XrefStream
    );

    let mut changed = pdf.bytes.clone();
    let at = changed.windows(8).position(|w| w == b"/XRefStm").unwrap();
    changed[at + 9] = b'x';
    assert!(
        build_inventory(
            &changed,
            StructureLimits::default(),
            &mut WorkBudget::unlimited()
        )
        .is_err()
    );
}

#[test]
fn mutations_never_panic() {
    let (mut pdf, _, _, xref) = original();
    let added = pdf.obj(3, "(new)");
    pdf.classic(
        &[(3, E::Used(added))],
        &format!("/Size 4 /Root 1 0 R /Prev {xref}"),
    );
    for i in 0..pdf.bytes.len() {
        for byte in [b' ', b'0', b'%', 0xff] {
            let mut changed = pdf.bytes.clone();
            changed[i] = byte;
            if let Ok(inv) = build_inventory(
                &changed,
                StructureLimits::default(),
                &mut WorkBudget::unlimited(),
            ) {
                assert_covers(&inv, changed.len());
            }
        }
    }
}

/// Many highly compressible object streams: each inflates 50 KB from a few
/// hundred bytes. The inventory charges every decode to the shared budget,
/// so the public `Limits` bound inventory construction as well.
#[test]
fn inventory_work_is_charged_to_the_budget() {
    const STREAMS: u32 = 100;
    let mut pdf = Pdf::new();
    let mut entries = vec![zero(), (1, E::Used(pdf.obj(1, "<< /Type /Catalog >>")))];
    let member = format!("({})", "a".repeat(50_000));
    for i in 0..STREAMS {
        let container = 3 + 2 * i;
        let header = format!("{} 0 ", container + 1);
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        encoder
            .write_all(format!("{header}{member}").as_bytes())
            .unwrap();
        let data = encoder.finish().unwrap();
        let dict = format!(
            "/Type /ObjStm /N 1 /First {} /Filter /FlateDecode",
            header.len()
        );
        entries.push((container, E::Used(pdf.stream_obj(container, &dict, &data))));
        entries.push((container + 1, E::Comp(container, 0)));
    }
    let size = 3 + 2 * STREAMS;
    pdf.xref_stream(2, &entries, &format!("/Size {size} /Root 1 0 R"));
    let limits = StructureLimits::default();
    let mut unlimited = WorkBudget::unlimited();
    build_inventory(&pdf.bytes, limits, &mut unlimited).unwrap();
    let used = u64::MAX - unlimited.remaining(BudgetKind::Work);
    let decoded = u64::from(STREAMS) * 50_000;
    let file = u64::try_from(pdf.bytes.len()).unwrap();
    // Every decode is charged (input and inflated bytes), and the charge
    // stays linear in the file and the decoded data.
    assert!(used >= decoded, "{used}");
    assert!(
        used <= 2 * file + decoded + u64::from(STREAMS) * 64,
        "{used}"
    );

    let mut exact = WorkBudget::new(Limits::unlimited().with_work(used));
    assert!(build_inventory(&pdf.bytes, limits, &mut exact).is_ok());
    let mut short = WorkBudget::new(Limits::unlimited().with_work(used - 1));
    let error = build_inventory(&pdf.bytes, limits, &mut short).unwrap_err();
    assert_eq!(error.kind, Kind::BudgetExhausted);
    assert!(error.is_inconclusive());
    assert_eq!(short.remaining(BudgetKind::Work), 0);
    let mut small = WorkBudget::new(Limits::unlimited().with_work(100_000));
    let error = build_inventory(&pdf.bytes, limits, &mut small).unwrap_err();
    assert_eq!(error.kind, Kind::BudgetExhausted);
}

/// Every white-space or comment run is a region of its own, so short
/// comment lines cost 16 bytes of inventory per input byte. The region,
/// object and compressed-member lists are held against the retained-bytes
/// budget while the inventory lives.
#[test]
fn inventory_memory_is_held_against_the_retained_budget() {
    let mut pdf = Pdf::new();
    pdf.raw(&b"%\n".repeat(512 * 1024));
    let catalog = pdf.obj(1, "<< /Type /Catalog >>");
    pdf.classic(&[zero(), (1, E::Used(catalog))], "/Size 2 /Root 1 0 R");
    let limits = StructureLimits::default();

    let mut budget = WorkBudget::unlimited();
    let inventory = build_inventory(&pdf.bytes, limits, &mut budget).unwrap();
    assert!(inventory.regions.len() > 1_000_000);
    let held = inventory.retained_bytes();
    let regions = inventory.regions.len() * std::mem::size_of::<crate::Region>();
    assert!(
        held >= regions && held <= 2 * regions + 4096,
        "{held} for {regions}"
    );
    assert_eq!(budget.retained().used(), held);
    drop(inventory);
    assert_eq!(budget.retained().used(), 0);

    let mut small = WorkBudget::new(Limits::unlimited().with_retained_bytes(held / 2));
    let error = build_inventory(&pdf.bytes, limits, &mut small).unwrap_err();
    assert_eq!(error.kind, Kind::RetainedBudgetExhausted);
    assert!(error.is_inconclusive());
    assert_eq!(small.retained().used(), 0);
}
