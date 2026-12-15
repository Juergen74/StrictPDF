//! Linearized files (ISO 32000-1 Annex F): the first-page section links
//! forward to the main section, and the two form the first revision.
//!
//! Fixtures are written twice: the first pass learns the offsets, the
//! second writes them. Every offset is printed with ten digits, so both
//! passes have the same length.

use strictpdf_core::{ObjRef, WorkBudget};

use crate::{
    EntryKind, Inventory, RegionKind, Section, StructureLimits, SyntaxError,
    SyntaxErrorKind as Kind, build_inventory,
};

/// Offsets learned in the first pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Layout {
    dictionary: usize,
    first_page: usize,
    catalog: usize,
    page: usize,
    pages: usize,
    main: usize,
    update: usize,
    /// The file length before any update.
    base_len: usize,
}

#[derive(Debug, Clone, Copy, Default)]
struct Options {
    /// Cross-reference streams instead of classic tables.
    streams: bool,
    /// The offset the first-page footer names; 0 when None.
    first_page_startxref: Option<usize>,
    /// Gives the main section a `/Prev`.
    main_prev: bool,
    /// Leaves out the linearization dictionary.
    no_dictionary: bool,
    /// The main table lists object 12 (the page) as free as well.
    main_lists_page_free: bool,
    /// Appends an incremental update that changes the page.
    update: bool,
}

fn row(offset: usize) -> String {
    format!("{offset:010} 00000 n \n")
}

/// Unfiltered xref stream data with `/W [1 4 2]`.
fn rows(entries: &[(u8, usize, u16)]) -> Vec<u8> {
    let mut data = Vec::new();
    for &(kind, field, generation) in entries {
        data.push(kind);
        data.extend(u32::try_from(field).unwrap().to_be_bytes());
        data.extend(generation.to_be_bytes());
    }
    data
}

fn stream(out: &mut Vec<u8>, number: u32, dict: &str, data: &[u8]) {
    out.extend(
        format!(
            "{number} 0 obj\n<< /Type /XRef /W [1 4 2] {dict} /Length {} >>\nstream\n",
            data.len()
        )
        .as_bytes(),
    );
    out.extend(data);
    out.extend(b"\nendstream\nendobj\n");
}

fn write(at: Layout, options: Options) -> (Vec<u8>, Layout) {
    let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut found = Layout::default();
    let first_page_startxref = options.first_page_startxref.unwrap_or(0);
    let main_prev = if options.main_prev {
        format!("/Prev {:010}", at.first_page)
    } else {
        String::new()
    };

    found.dictionary = out.len();
    if !options.no_dictionary {
        out.extend(
            format!(
                "10 0 obj\n<< /Linearized 1 /L {:010} >>\nendobj\n",
                at.base_len
            )
            .as_bytes(),
        );
    }
    found.first_page = out.len();
    if options.streams {
        let data = rows(&[
            (1, at.dictionary, 0),
            (1, at.catalog, 0),
            (1, at.page, 0),
            (1, at.first_page, 0),
        ]);
        let dict = format!("/Index [10 4] /Size 14 /Root 11 0 R /Prev {:010}", at.main);
        stream(&mut out, 13, &dict, &data);
    } else {
        out.extend(b"xref\n10 3\n");
        for offset in [at.dictionary, at.catalog, at.page] {
            out.extend(row(offset).as_bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size 13 /Root 11 0 R /ID [<01> <02>] /Prev {:010} >>\n",
                at.main
            )
            .as_bytes(),
        );
    }
    out.extend(format!("startxref\n{first_page_startxref:010}\n%%EOF\n").as_bytes());

    found.catalog = out.len();
    out.extend(b"11 0 obj\n<< /Type /Catalog /Pages 1 0 R >>\nendobj\n");
    found.page = out.len();
    out.extend(b"12 0 obj\n<< /Type /Page /Parent 1 0 R >>\nendobj\n");
    found.pages = out.len();
    out.extend(b"1 0 obj\n<< /Type /Pages /Kids [12 0 R] /Count 1 >>\nendobj\n");

    found.main = out.len();
    if options.streams {
        let data = rows(&[(0, 0, 65535), (1, at.pages, 0), (1, at.main, 0)]);
        stream(
            &mut out,
            2,
            &format!("/Index [0 3] /Size 3 {main_prev}"),
            &data,
        );
    } else {
        out.extend(b"xref\n0 2\n0000000000 65535 f \n");
        out.extend(row(at.pages).as_bytes());
        if options.main_lists_page_free {
            out.extend(b"12 1\n0000000000 65535 f \n");
            out.extend(format!("trailer\n<< /Size 13 {main_prev} >>\n").as_bytes());
        } else {
            out.extend(format!("trailer\n<< /Size 2 {main_prev} >>\n").as_bytes());
        }
    }
    out.extend(format!("startxref\n{:010}\n%%EOF\n", at.first_page).as_bytes());

    found.base_len = out.len();
    if options.update {
        let page = out.len();
        out.extend(b"12 0 obj\n<< /Type /Page /Parent 1 0 R /Rotate 90 >>\nendobj\n");
        found.update = out.len();
        out.extend(b"xref\n12 1\n");
        out.extend(row(page).as_bytes());
        out.extend(
            format!(
                "trailer\n<< /Size 13 /Root 11 0 R /Prev {:010} >>\nstartxref\n{:010}\n%%EOF\n",
                at.first_page, at.update
            )
            .as_bytes(),
        );
    }
    (out, found)
}

fn linearized(options: Options) -> (Vec<u8>, Layout) {
    let (_, layout) = write(Layout::default(), options);
    let (bytes, again) = write(layout, options);
    assert_eq!(layout, again, "both passes must lay the file out alike");
    (bytes, layout)
}

fn inventory(bytes: &[u8]) -> Result<Inventory, SyntaxError> {
    build_inventory(
        bytes,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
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
fn classic_linearized_file_is_one_revision() {
    let (bytes, at) = linearized(Options::default());
    let inv = inventory(&bytes).unwrap();
    assert_covers(&inv, bytes.len());
    assert_eq!(inv.revisions.len(), 1);
    let revision = &inv.revisions[0];
    let main = revision.main.as_deref().unwrap();
    assert_eq!(revision.section_offset(), at.first_page);
    assert_eq!(revision.prev, None);
    // The revision ends with the final footer, which names the first page.
    assert_eq!(revision.footer.xref_offset, at.first_page);
    assert_eq!(revision.footer.eof.end + 1, bytes.len());
    assert_eq!(main.first_page_footer.xref_offset, 0);
    assert!(matches!(&main.section, Section::Classic(s) if s.xref.start == at.main));
    // The first-page trailer is the trailer: it has /Root, the main one not.
    assert!(revision.trailer().get(b"Root").unique().is_some());
    assert_eq!(revision.sections().count(), 2);

    for (object, offset) in [(0, None), (1, Some(at.pages)), (10, Some(at.dictionary))] {
        let kind = inv.entry(object).unwrap().1.kind;
        match offset {
            Some(offset) => assert_eq!(kind, EntryKind::InUse { offset }),
            None => assert!(matches!(kind, EntryKind::Free { .. })),
        }
    }
    let kinds = |kind| inv.regions.iter().filter(|r| r.kind == kind).count();
    assert_eq!(kinds(RegionKind::XrefTable), 2);
    assert_eq!(kinds(RegionKind::Trailer), 2);
    assert_eq!(kinds(RegionKind::Footer), 2);
    assert_eq!(kinds(RegionKind::Object), 4);

    let linearization = inv.linearization.unwrap();
    assert_eq!(linearization.object, ObjRef::new(10, 0));
    assert_eq!(linearization.span.start, at.dictionary);
    assert_eq!(linearization.file_length, Some(bytes.len() as u64));
}

#[test]
fn stream_linearized_file_is_one_revision() {
    let (bytes, at) = linearized(Options {
        streams: true,
        ..Options::default()
    });
    let inv = inventory(&bytes).unwrap();
    assert_covers(&inv, bytes.len());
    assert_eq!(inv.revisions.len(), 1);
    let main = inv.revisions[0].main.as_deref().unwrap();
    // The main stream has no /Root; the first-page stream has.
    let Section::Stream(stream) = &main.section else {
        panic!("main section is a stream");
    };
    assert_eq!(stream.root, None);
    assert_eq!(stream.object.span.start, at.main);
    assert!(inv.object_at(at.first_page).is_some());
    assert!(inv.object_at(at.main).is_some());
    assert!(inv.linearization.is_some());
}

#[test]
fn update_after_linearization_links_back_to_the_first_page() {
    let (bytes, at) = linearized(Options {
        update: true,
        ..Options::default()
    });
    let inv = inventory(&bytes).unwrap();
    assert_covers(&inv, bytes.len());
    assert_eq!(inv.revisions.len(), 2);
    let (base, update) = (&inv.revisions[0], &inv.revisions[1]);
    assert!(base.main.is_some());
    assert!(update.main.is_none());
    assert_eq!(update.prev, Some(at.first_page));
    // The base ends with the old final footer, which still names the
    // first page.
    assert_eq!(base.footer.xref_offset, at.first_page);
    assert_eq!(update.span.start, base.footer.eof.end);
    assert_eq!(inv.entry(12).unwrap().0, 1);
    assert_eq!(inv.entry_as_of(0, 12).unwrap().0, 0);
    // /L no longer matches: the file changed after linearization.
    assert_ne!(
        inv.linearization.unwrap().file_length,
        Some(bytes.len() as u64)
    );
}

#[test]
fn first_page_entry_wins_over_a_main_free_entry() {
    let (bytes, at) = linearized(Options {
        main_lists_page_free: true,
        ..Options::default()
    });
    let inv = inventory(&bytes).unwrap();
    assert_eq!(
        inv.entry(12).unwrap().1.kind,
        EntryKind::InUse { offset: at.page }
    );
}

#[test]
fn first_page_footer_may_name_its_own_section() {
    let (_, at) = linearized(Options::default());
    let (bytes, _) = linearized(Options {
        first_page_startxref: Some(at.first_page),
        ..Options::default()
    });
    assert!(inventory(&bytes).is_ok());
}

#[test]
fn first_page_footer_naming_another_offset_is_rejected() {
    let (bytes, _) = linearized(Options {
        first_page_startxref: Some(5),
        ..Options::default()
    });
    let error = inventory(&bytes).unwrap_err();
    assert_eq!(error.kind, Kind::InvalidEof, "{error}");
}

#[test]
fn main_section_with_prev_is_rejected() {
    let (bytes, at) = linearized(Options {
        main_prev: true,
        ..Options::default()
    });
    let error = inventory(&bytes).unwrap_err();
    assert_eq!(error.kind, Kind::InvalidRevisionLink, "{error}");
    assert_eq!(error.offset, at.main);
}

#[test]
fn forward_prev_without_linearization_dictionary_is_rejected() {
    // Without the dictionary, the section the footer names is an ordinary
    // one, which the final footer must follow.
    let (bytes, _) = linearized(Options {
        no_dictionary: true,
        ..Options::default()
    });
    let error = inventory(&bytes).unwrap_err();
    assert_eq!(error.kind, Kind::InvalidEof, "{error}");
    assert!(error.detail.contains("final startxref"), "{error}");
}

#[test]
fn linearization_dictionary_alone_does_not_make_a_layout() {
    // A dictionary followed by an ordinary single section: read as an
    // ordinary file, which must then index the dictionary object.
    let mut bytes = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    bytes.extend(b"5 0 obj\n<< /Linearized 1 /L 1000 >>\nendobj\n");
    let catalog = bytes.len();
    bytes.extend(b"1 0 obj\n<< /Type /Catalog >>\nendobj\n");
    let xref = bytes.len();
    bytes.extend(b"xref\n0 2\n0000000000 65535 f \n");
    bytes.extend(row(catalog).as_bytes());
    bytes.extend(
        format!("trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    let error = inventory(&bytes).unwrap_err();
    assert_eq!(error.kind, Kind::UnownedBytes, "{error}");
}

#[test]
fn mutations_never_panic() {
    let (bytes, _) = linearized(Options::default());
    for i in 0..bytes.len() {
        for byte in [b' ', b'0', b'%', 0xff] {
            let mut changed = bytes.clone();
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

#[test]
fn adobe_linearized_corpus_file_is_read() {
    // Linearized by Adobe PDF Services from the plain file next to it
    // (tests/curated/README.md).
    let linearized = include_bytes!(
        "../../../tests/curated/linearize/veraPDF test suite 6-5-1-t02-pass-a-linearized.pdf"
    );
    let plain =
        include_bytes!("../../../tests/curated/linearize/veraPDF test suite 6-5-1-t02-pass-a.pdf");
    let inv = inventory(linearized).unwrap();
    assert_covers(&inv, linearized.len());
    assert_eq!(inv.revisions.len(), 1);
    assert!(inv.revisions[0].main.is_some());
    assert_eq!(
        inv.linearization.unwrap().file_length,
        Some(linearized.len() as u64)
    );
    let plain = inventory(plain).unwrap();
    assert!(plain.linearization.is_none());
    assert!(plain.revisions[0].main.is_none());
}
