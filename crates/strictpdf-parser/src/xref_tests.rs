//! Classic cross-reference tests, ported from the 0.8 reference
//! (`src/pdf/syntax/xref_tests.rs`).

use strictpdf_core::{BudgetKind, Limits, ObjRef, WorkBudget};

use crate::{
    EntryCheck, EntryKind, StructureLimits, SyntaxErrorKind as Kind, XrefSection,
    parse_final_xref_section, verify_entries,
};

type Fixture<'a> = &'a [(u32, u16, &'a [u8])];

fn fixture(objects: Fixture<'_>, subsections: &[&[(u32, u64, u16, u8)]], trailer: &str) -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    for (number, generation, body) in objects {
        pdf.extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n");
    for section in subsections {
        pdf.extend_from_slice(format!("{} {}\n", section[0].0, section.len()).as_bytes());
        for (_, first, generation, flag) in *section {
            pdf.extend_from_slice(
                format!("{first:010} {generation:05} {} \n", *flag as char).as_bytes(),
            );
        }
    }
    pdf.extend_from_slice(
        format!("trailer\n<< {trailer} >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

fn basic() -> Vec<u8> {
    fixture(
        &[(1, 0, b"<< /Type /Catalog >>")],
        &[&[(0, 0, 65535, b'f'), (1, 9, 0, b'n')]],
        "/Size 2 /Root 1 0 R",
    )
}

fn read(pdf: &[u8]) -> (XrefSection, Vec<(ObjRef, EntryCheck)>) {
    let limits = StructureLimits::default();
    let section = parse_final_xref_section(pdf, limits).unwrap();
    let checks = verify_entries(pdf, &section, limits, &mut WorkBudget::unlimited()).unwrap();
    (section, checks)
}

fn has(section: &XrefSection, kind: Kind) -> bool {
    section.diagnostics.iter().any(|e| e.kind == kind)
}

fn error(pdf: &[u8], kind: Kind) {
    assert_eq!(
        parse_final_xref_section(pdf, StructureLimits::default())
            .unwrap_err()
            .kind,
        kind
    );
}

fn replace(pdf: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let pos = pdf.windows(from.len()).position(|v| v == from).unwrap();
    let mut v = pdf.to_vec();
    v.splice(pos..pos + from.len(), to.iter().copied());
    v
}

fn text(pdf: &[u8], span: strictpdf_core::ByteSpan) -> &[u8] {
    span.slice(pdf).unwrap()
}

#[test]
fn single_section_and_spans() {
    let pdf = basic();
    let (t, checks) = read(&pdf);
    assert_eq!(text(&pdf, t.xref), b"xref");
    assert_eq!(text(&pdf, t.subsections[0].header), b"0 2");
    assert_eq!(
        text(&pdf, t.subsections[0].entries[0].span),
        b"0000000000 65535 f \n"
    );
    assert!(matches!(
        t.subsections[0].entries[0].kind,
        EntryKind::Free { next: 0 }
    ));
    assert!(matches!(
        t.subsections[0].entries[1].kind,
        EntryKind::InUse { offset: 9 }
    ));
    assert_eq!(checks[0].1, EntryCheck::Free);
    assert!(matches!(checks[1].1, EntryCheck::Verified { .. }));
    assert_eq!(text(&pdf, t.trailer_keyword), b"trailer");
    assert_eq!(text(&pdf, t.trailer.span), b"<< /Size 2 /Root 1 0 R >>");
    assert_eq!(t.span.start, t.xref.start);
    assert_eq!(t.span.end, t.trailer.span.end);
    assert_eq!(text(&pdf, t.footer.startxref), b"startxref");
    assert_eq!(text(&pdf, t.footer.eof), b"%%EOF");
    assert_eq!(
        std::str::from_utf8(text(&pdf, t.footer.offset_line))
            .unwrap()
            .parse::<usize>()
            .unwrap(),
        t.xref.start
    );
    assert!(t.diagnostics.is_empty());
    assert!(!t.is_update());
}

#[test]
fn blank_whitespace_lines_before_trailer_are_accepted() {
    let mut pdf = basic();
    let trailer = pdf.windows(7).position(|w| w == b"trailer").unwrap();
    pdf.splice(trailer..trailer, b"\r\n \t\r\n".iter().copied());
    let (t, _) = read(&pdf);
    assert_eq!(text(&pdf, t.trailer_keyword), b"trailer");
    assert_eq!(
        &pdf[t.xref.end..t.trailer_keyword.start],
        b"\n0 2\n0000000000 65535 f \n0000000009 00000 n \n\r\n \t\r\n"
    );
}

#[test]
fn multiple_subsections_gaps_and_generations() {
    let pdf = fixture(
        &[(2, 4, b"false")],
        &[&[(0, 0, 65535, b'f')], &[(2, 9, 4, b'n')]],
        "/Size 3 /Root 2 4 R",
    );
    let (t, checks) = read(&pdf);
    assert_eq!(t.subsections.len(), 2);
    assert_eq!(t.subsections[1].first, 2);
    assert!(matches!(checks[1], (id, EntryCheck::Verified { .. }) if id == ObjRef::new(2, 4)));
}

#[test]
fn footer_context_offsets_and_endings() {
    let pdf = basic();
    let (t, _) = read(&pdf);
    let offset_text = text(&pdf, t.footer.offset_line).to_vec();
    error(
        &replace(&pdf, &offset_text, b"999999"),
        Kind::InvalidStartxref,
    );
    error(&replace(&pdf, &offset_text, b"0"), Kind::MissingXref);
    // ISO 19005 §6.1.4: the keyword line holds `xref` and one EOL marker.
    error(&replace(&pdf, b"xref\n", b"xref \n"), Kind::XrefKeywordEol);
    error(&replace(&pdf, b"xref\n", b"xref "), Kind::XrefKeywordEol);
    error(&replace(&pdf, b"xref\n", b"xrefs\n"), Kind::MissingXref);
    error(
        &replace(&pdf, b"startxref", b"startxreX"),
        Kind::MissingStartxref,
    );
    error(&replace(&pdf, b"%%EOF", b"%%EO"), Kind::InvalidEof);
    error(&replace(&pdf, &offset_text, b"xx"), Kind::InvalidStartxref);
    let mut trailing = pdf.clone();
    trailing.extend_from_slice(b" \t\r\n\0");
    read(&trailing);
    error(&replace(&pdf, b"%%EOF", b"x%%EOF"), Kind::InvalidEof);
    for eol in ["\r", "\r\n"] {
        let mut data = pdf[..t.footer.startxref.start].to_vec();
        data.extend_from_slice(
            format!("startxref{eol}{}{eol}%%EOF{eol}", t.footer.xref_offset).as_bytes(),
        );
        read(&data);
    }
    let marker = b"(startxref\\n999\\n%%EOF)".as_slice();
    let fake = fixture(
        &[(1, 0, marker)],
        &[&[(0, 0, 65535, b'f'), (1, 9, 0, b'n')]],
        "/Size 2 /Root 1 0 R",
    );
    assert!(matches!(read(&fake).1[1].1, EntryCheck::Verified { .. }));
}

#[test]
fn fixed_width_entry_and_range_errors() {
    let pdf = basic();
    let row = b"0000000009 00000 n \n";
    for replacement in [
        b"00000000x9 00000 n \n".as_slice(),
        b"0000000009 00000 z \n",
        b"0000000009 0000x n \n",
        b"0000000009 00000 n  \n",
        b"0000000009\t00000 n \n",
        b"0000000009 65536 n \n",
    ] {
        error(&replace(&pdf, row, replacement), Kind::InvalidXrefEntry);
    }
    error(
        &replace(&pdf, row, b"9999999999 00000 n \n"),
        Kind::InvalidObjectOffset,
    );
    error(
        &replace(&pdf, b"0000000000 65535 f \n", b"0000000000 00000 f \n"),
        Kind::InvalidFreeEntry,
    );
    error(
        &replace(&pdf, b"0000000000 65535 f \n", b"0000000000 65535 n \n"),
        Kind::InvalidInUseEntry,
    );
    for ending in [b" \r".as_slice(), b"\r\n"] {
        let mut row2 = b"0000000009 00000 n".to_vec();
        row2.extend_from_slice(ending);
        read(&replace(&pdf, row, &row2));
    }
    error(
        &replace(&pdf, b"0 2\n", b"18446744073709551615 2\n"),
        Kind::InvalidXrefRange,
    );
    error(
        &replace(&pdf, b"0 2\n", b"4294967295 2\n"),
        Kind::ResourceLimit,
    );
    let overlap = fixture(
        &[],
        &[&[(0, 0, 65535, b'f')], &[(0, 0, 65535, b'f')]],
        "/Size 1 /Root 1 0 R",
    );
    error(&overlap, Kind::OverlappingSubsections);
}

#[test]
fn trailer_diagnostics_and_revision_links() {
    for (trailer, kind) in [
        ("/Size 3 /Root 1 0 R", Kind::InvalidSize),
        ("/Size 2 /Root /Bad", Kind::InvalidRoot),
        ("/Size 2", Kind::InvalidRoot),
        ("/Size 2 /Size 2 /Root 1 0 R", Kind::DuplicateTrailerKey),
    ] {
        let pdf = fixture(
            &[(1, 0, b"null")],
            &[&[(0, 0, 65535, b'f'), (1, 9, 0, b'n')]],
            trailer,
        );
        assert!(has(&read(&pdf).0, kind), "{trailer}");
    }
    for (trailer, prev, stm) in [
        ("/Size 2 /Root 1 0 R /Prev 12", Some(12), None),
        ("/Size 2 /Root 1 0 R /XRefStm 12", None, Some(12)),
    ] {
        let pdf = fixture(
            &[(1, 0, b"null")],
            &[&[(0, 0, 65535, b'f'), (1, 9, 0, b'n')]],
            trailer,
        );
        let (t, _) = read(&pdf);
        assert_eq!((t.prev, t.xref_stm), (prev, stm));
        assert!(t.is_update());
        assert!(t.diagnostics.is_empty(), "{:?}", t.diagnostics);
    }

    let pdf = fixture(
        &[(1, 0, b"null")],
        &[&[(0, 0, 65535, b'f'), (1, 9, 0, b'n')]],
        "/Size 2 /Root 1 0 R /Encrypt 3 0 R /Info 4 0 R /ID [<aa> <bb>]",
    );
    let (t, _) = read(&pdf);
    let trailer = t.trailer.as_dictionary().unwrap();
    for key in [b"Encrypt".as_slice(), b"Info", b"ID"] {
        assert!(trailer.get(key).unique().is_some());
    }
}

#[test]
fn overlapping_objects_are_reported() {
    let data = b"2 0 obj\nnull\nendobj\n";
    let mut pdf = b"%PDF-1.7\n1 0 obj\n".to_vec();
    pdf.extend(format!("<< /Length {} >>\nstream\n", data.len()).as_bytes());
    let second_offset = pdf.len();
    pdf.extend_from_slice(data);
    pdf.extend_from_slice(b"endstream\nendobj\n");
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n0 3\n0000000000 65535 f \n0000000009 00000 n \n{second_offset:010} 00000 n \ntrailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    let (_, checks) = read(&pdf);
    assert!(matches!(
        &checks[2].1,
        EntryCheck::Failed(error)
            if error.kind == Kind::InvalidObjectOffset
                && error.detail == "object starts inside another indexed object"
    ));
}

#[test]
fn verification_reports_mismatches_without_repair() {
    for (entry, expected) in [
        (2, Kind::ObjectNumberMismatch),
        (1, Kind::GenerationMismatch),
    ] {
        let generation = if entry == 1 { 2 } else { 0 };
        let pdf = fixture(
            &[(1, 0, b"null")],
            &[&[(0, 0, 65535, b'f')], &[(entry, 9, generation, b'n')]],
            &format!("/Size {} /Root 1 0 R", entry + 1),
        );
        let (_, checks) = read(&pdf);
        assert!(matches!(&checks[1].1, EntryCheck::Failed(e) if e.kind == expected));
    }
    let pdf = replace(&basic(), b"0000000009 00000 n \n", b"0000000010 00000 n \n");
    assert!(matches!(&read(&pdf).1[1].1, EntryCheck::Failed(_)));
}

#[test]
fn limits_are_explicit() {
    let pdf = basic();
    let mut limits = StructureLimits {
        xref_entries: 1,
        ..StructureLimits::default()
    };
    let parse = |limits| parse_final_xref_section(&pdf, limits);
    assert_eq!(parse(limits).unwrap_err().kind, Kind::ResourceLimit);
    limits.xref_entries = 2;
    limits.xref_subsections = 0;
    assert_eq!(parse(limits).unwrap_err().kind, Kind::ResourceLimit);
    limits.xref_subsections = 1;
    let section = parse(limits).unwrap();
    // One unit per entry plus the 35 bytes of `1 0 obj ... endobj`.
    let used = 1 + 1 + 35;
    let budget = |work| WorkBudget::new(Limits::unlimited().with_work(work));
    let mut exact = budget(used);
    assert!(verify_entries(&pdf, &section, limits, &mut exact).is_ok());
    assert_eq!(exact.remaining(BudgetKind::Work), 0);
    assert_eq!(
        verify_entries(&pdf, &section, limits, &mut budget(used - 1))
            .unwrap_err()
            .kind,
        Kind::ResourceLimit
    );
    limits.footer_bytes = 4;
    assert!(parse(limits).is_err());
}

#[test]
fn independently_calculated_literal_fixture() {
    let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\nxref\n0 2\n0000000000 65535 f \n0000000009 00000 n \ntrailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n45\n%%EOF\n";
    let (t, checks) = read(pdf);
    assert_eq!(t.footer.xref_offset, 45);
    assert!(matches!(checks[1].1, EntryCheck::Verified { .. }));
}

#[test]
fn indexed_offset_inside_stream_is_not_a_verified_object() {
    let data = b"before\n2 0 obj\nnull\nendobj\nafter";
    let mut pdf = b"%PDF-1.7\n1 0 obj\n".to_vec();
    pdf.extend(format!("<< /Length {} >>\nstream\n", data.len()).as_bytes());
    let start = pdf.len();
    pdf.extend_from_slice(data);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");
    let fake = start + data.windows(7).position(|s| s == b"2 0 obj").unwrap();
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 3\n0000000000 65535 f \n{:010} 00000 n \n{fake:010} 00000 n \ntrailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", 9).as_bytes());
    let (_, checks) = read(&pdf);
    assert!(matches!(checks[1].1, EntryCheck::Verified { .. }));
    assert!(matches!(&checks[2].1, EntryCheck::Failed(e) if e.kind == Kind::InvalidObjectOffset));
}

#[test]
fn malformed_sections_and_stream_xrefs_are_explicit() {
    let pdf = basic();
    error(&replace(&pdf, b"0 2\n", b"0 0\n"), Kind::UnsupportedSyntax);
    error(&replace(&pdf, b"0 2\n", b"0  2\n"), Kind::InvalidSubsection);
    error(
        &replace(&pdf, b"trailer\n", b"startxref\n"),
        Kind::MissingTrailer,
    );
    let bad_free = replace(&pdf, b"0000000000 65535 f \n", b"0000000002 65535 f \n");
    assert!(has(&read(&bad_free).0, Kind::InvalidFreeEntry));
    let (t, _) = read(&pdf);
    let offset_text = text(&pdf, t.footer.offset_line).to_vec();
    error(&replace(&pdf, &offset_text, b"9"), Kind::UnsupportedSyntax);
    error(
        &replace(&pdf, b"<< /Size 2 /Root 1 0 R >>", b"[1]"),
        Kind::InvalidTrailer,
    );
}

#[test]
fn indirect_length_does_not_claim_object_complete() {
    let pdf = fixture(
        &[(1, 0, b"<< /Length 2 0 R >>\nstream\nstartxref\n%%EOF")],
        &[&[(0, 0, 65535, b'f'), (1, 9, 0, b'n')]],
        "/Size 2 /Root 1 0 R",
    );
    assert_eq!(read(&pdf).1[1].1, EntryCheck::Incomplete);
}

#[test]
fn every_truncation_of_a_classic_file_fails_cleanly() {
    let pdf = basic();
    for end in 0..pdf.len() - 1 {
        if let Ok(section) = parse_final_xref_section(&pdf[..end], StructureLimits::default()) {
            panic!("accepted truncation at {end}: {section:?}");
        }
    }
}

/// DESIGN_RATIONALE §2.3: `in-use entries × input bytes` made a normal 4 MB
/// file with 40k objects hit the limit. The charge is now the bytes read.
#[test]
fn verification_work_is_linear_in_the_file() {
    let count = 40_000u32;
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for number in 1..=count {
        offsets.push(pdf.len());
        let body = if number == 1 {
            "<< /Type /Catalog >>".to_owned()
        } else {
            format!("[{number} (padding padding padding padding padding padding)]")
        };
        pdf.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", count + 1).as_bytes());
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            count + 1
        )
        .as_bytes(),
    );
    let limits = StructureLimits::default();
    let section = parse_final_xref_section(&pdf, limits).unwrap();
    let mut budget = WorkBudget::new(Limits::default());
    let checks = verify_entries(&pdf, &section, limits, &mut budget).unwrap();
    assert!(
        checks
            .iter()
            .skip(1)
            .all(|(_, c)| matches!(c, EntryCheck::Verified { .. }))
    );
    let used = Limits::default().work - budget.remaining(BudgetKind::Work);
    // Every object byte once (each span ends before its EOL), plus one unit
    // per entry: about 3 MiB here, where in-use × input was over 110 GiB.
    let object_bytes = xref as u64 - 9 - u64::from(count);
    assert_eq!(used, object_bytes + u64::from(count) + 1);
}

/// A malformed token reports its start, but the lexer scanned all of it:
/// a failed entry is charged as far as the parse read.
#[test]
fn failed_entries_are_charged_what_the_parse_scanned() {
    let long = format!("({}", "a".repeat(500_000));
    let pdf = fixture(
        &[(1, 0, b"<< /Type /Catalog >>"), (2, 0, long.as_bytes())],
        &[&[(0, 0, 65535, b'f'), (1, 9, 0, b'n'), (2, 45, 0, b'n')]],
        "/Size 3 /Root 1 0 R",
    );
    let limits = StructureLimits::default();
    let section = parse_final_xref_section(&pdf, limits).unwrap();
    let mut budget = WorkBudget::unlimited();
    let checks = verify_entries(&pdf, &section, limits, &mut budget).unwrap();
    assert!(
        matches!(checks[2].1, EntryCheck::Failed(_)),
        "{:?}",
        checks[2]
    );
    let used = u64::MAX - budget.remaining(BudgetKind::Work);
    assert!(used > 500_000, "{used}");
}
