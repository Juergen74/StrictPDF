//! End to end: bytes in, report out, through every layer.

// Helpers outside #[test] functions are test code too.
#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf::{Limits, RuleOutcome, ValidationStatus, Validator, validate_pdfa3b};
use test_pdf::simple;

fn outcomes(report: &strictpdf::ValidationReport) -> Vec<(&str, RuleOutcome)> {
    report
        .rules
        .iter()
        .map(|r| (r.rule_id.as_str(), r.outcome))
        .collect()
}

/// A metadata stream identifying PDF/A-3B.
const XMP: &str = "stream:<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" \
xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\"><pdfaid:part>3</pdfaid:part>\
<pdfaid:conformance>B</pdfaid:conformance></rdf:Description></rdf:RDF></x:xmpmeta>\
<?xpacket end=\"w\"?>";

#[test]
fn a_file_passing_every_rule_is_compliant() {
    let pdf = simple("/Metadata 3 0 R", &[XMP], "/ID [<01> <02>]");
    let report = validate_pdfa3b(&pdf.bytes);
    assert_eq!(
        outcomes(&report),
        [
            ("R-6.1.2-1", RuleOutcome::Passed),
            ("R-6.1.2-2", RuleOutcome::Passed),
            ("R-6.1.3-1", RuleOutcome::Passed),
            ("R-6.1.3-2", RuleOutcome::Passed),
            ("R-6.1.3-3", RuleOutcome::Passed),
            ("R-6.1.4-2", RuleOutcome::Passed),
            ("R-6.1.6-1", RuleOutcome::Passed),
            ("R-6.1.6-2", RuleOutcome::Passed),
            ("R-6.1.7.1-1", RuleOutcome::Passed),
            ("R-6.1.7.1-2", RuleOutcome::Passed),
            ("R-6.1.7.1-3", RuleOutcome::Passed),
            ("R-6.1.7.2-1", RuleOutcome::Passed),
            ("R-6.1.8-1", RuleOutcome::NotApplicable),
            ("R-6.1.9-1", RuleOutcome::Passed),
            ("R-6.1.10-1", RuleOutcome::NotApplicable),
            ("R-6.1.12-1", RuleOutcome::NotApplicable),
            ("R-6.1.12-2", RuleOutcome::NotApplicable),
            ("R-6.1.13-1", RuleOutcome::Passed),
            ("R-6.1.13-2", RuleOutcome::Passed),
            ("R-6.1.13-3", RuleOutcome::Passed),
            ("R-6.1.13-4", RuleOutcome::Passed),
            ("R-6.1.13-5", RuleOutcome::Passed),
            ("R-6.1.13-7", RuleOutcome::Passed),
            ("R-6.1.13-8", RuleOutcome::NotApplicable),
            ("R-6.1.13-9", RuleOutcome::NotApplicable),
            ("R-6.1.13-10", RuleOutcome::NotApplicable),
            ("R-6.1.13-11", RuleOutcome::NotApplicable),
            ("R-6.2.2-1", RuleOutcome::Passed),
            ("R-6.2.2-2", RuleOutcome::Passed),
            ("R-6.2.3-1", RuleOutcome::NotApplicable),
            ("R-6.2.3-2", RuleOutcome::NotApplicable),
            ("R-6.2.3-3", RuleOutcome::NotApplicable),
            ("R-6.2.4.2-1", RuleOutcome::NotApplicable),
            ("R-6.2.4.2-2", RuleOutcome::NotApplicable),
            ("R-6.2.4.3-2", RuleOutcome::NotApplicable),
            ("R-6.2.4.3-3", RuleOutcome::NotApplicable),
            ("R-6.2.4.3-4", RuleOutcome::NotApplicable),
            ("R-6.2.4.4-1", RuleOutcome::NotApplicable),
            ("R-6.2.4.4-2", RuleOutcome::NotApplicable),
            ("R-6.2.5-1", RuleOutcome::NotApplicable),
            ("R-6.2.5-2", RuleOutcome::NotApplicable),
            ("R-6.2.5-3", RuleOutcome::NotApplicable),
            ("R-6.2.5-4", RuleOutcome::NotApplicable),
            ("R-6.2.5-5", RuleOutcome::NotApplicable),
            ("R-6.2.5-6", RuleOutcome::NotApplicable),
            ("R-6.2.6-1", RuleOutcome::NotApplicable),
            ("R-6.2.8-1", RuleOutcome::NotApplicable),
            ("R-6.2.8-2", RuleOutcome::NotApplicable),
            ("R-6.2.8-3", RuleOutcome::NotApplicable),
            ("R-6.2.8-4", RuleOutcome::NotApplicable),
            ("R-6.2.8-5", RuleOutcome::NotApplicable),
            ("R-6.2.8.3-1", RuleOutcome::NotApplicable),
            ("R-6.2.8.3-2", RuleOutcome::NotApplicable),
            ("R-6.2.8.3-3", RuleOutcome::NotApplicable),
            ("R-6.2.8.3-4", RuleOutcome::NotApplicable),
            ("R-6.2.8.3-5", RuleOutcome::NotApplicable),
            ("R-6.2.9-1", RuleOutcome::NotApplicable),
            ("R-6.2.9-2", RuleOutcome::NotApplicable),
            ("R-6.2.9-3", RuleOutcome::NotApplicable),
            ("R-6.2.10-1", RuleOutcome::NotApplicable),
            ("R-6.2.10-2", RuleOutcome::NotApplicable),
            ("R-6.2.11.2-1", RuleOutcome::NotApplicable),
            ("R-6.2.11.2-2", RuleOutcome::NotApplicable),
            ("R-6.2.11.2-3", RuleOutcome::NotApplicable),
            ("R-6.2.11.2-4", RuleOutcome::NotApplicable),
            ("R-6.2.11.2-5", RuleOutcome::NotApplicable),
            ("R-6.2.11.2-6", RuleOutcome::NotApplicable),
            ("R-6.2.11.2-7", RuleOutcome::NotApplicable),
            ("R-6.2.11.3.1-1", RuleOutcome::NotApplicable),
            ("R-6.2.11.3.2-1", RuleOutcome::NotApplicable),
            ("R-6.2.11.3.3-1", RuleOutcome::NotApplicable),
            ("R-6.2.11.3.3-2", RuleOutcome::NotApplicable),
            ("R-6.2.11.3.3-3", RuleOutcome::NotApplicable),
            ("R-6.2.11.4.1-1", RuleOutcome::NotApplicable),
            ("R-6.2.11.4.1-2", RuleOutcome::NotApplicable),
            ("R-6.2.11.4.2-1", RuleOutcome::NotApplicable),
            ("R-6.2.11.4.2-2", RuleOutcome::NotApplicable),
            ("R-6.2.11.5-1", RuleOutcome::NotApplicable),
            ("R-6.2.11.6-1", RuleOutcome::NotApplicable),
            ("R-6.2.11.6-2", RuleOutcome::NotApplicable),
            ("R-6.2.11.6-3", RuleOutcome::NotApplicable),
            ("R-6.2.11.6-4", RuleOutcome::NotApplicable),
            ("R-6.2.11.8-1", RuleOutcome::NotApplicable),
            ("R-6.3.1-1", RuleOutcome::NotApplicable),
            ("R-6.3.2-1", RuleOutcome::NotApplicable),
            ("R-6.3.2-2", RuleOutcome::NotApplicable),
            ("R-6.3.3-1", RuleOutcome::NotApplicable),
            ("R-6.3.3-2", RuleOutcome::NotApplicable),
            ("R-6.3.3-3", RuleOutcome::NotApplicable),
            ("R-6.3.3-4", RuleOutcome::NotApplicable),
            ("R-6.4.1-1", RuleOutcome::NotApplicable),
            ("R-6.4.1-2", RuleOutcome::NotApplicable),
            ("R-6.4.1-3", RuleOutcome::NotApplicable),
            ("R-6.4.2-1", RuleOutcome::NotApplicable),
            ("R-6.4.2-2", RuleOutcome::Passed),
            ("R-6.4.3-1", RuleOutcome::NotApplicable),
            ("R-6.4.3-2", RuleOutcome::NotApplicable),
            ("R-6.4.3-3", RuleOutcome::NotApplicable),
            ("R-6.5.1-1", RuleOutcome::NotApplicable),
            ("R-6.5.1-2", RuleOutcome::NotApplicable),
            ("R-6.5.2-1", RuleOutcome::Passed),
            ("R-6.5.2-2", RuleOutcome::Passed),
            ("R-6.6.2.1-1", RuleOutcome::Passed),
            ("R-6.6.2.1-2", RuleOutcome::Passed),
            ("R-6.6.2.1-3", RuleOutcome::Passed),
            ("R-6.6.2.1-4", RuleOutcome::Passed),
            ("R-6.6.2.1-5", RuleOutcome::Passed),
            ("R-6.6.4-1", RuleOutcome::Passed),
            ("R-6.6.4-2", RuleOutcome::Passed),
            ("R-6.6.4-3", RuleOutcome::Passed),
            ("R-6.6.4-4", RuleOutcome::Passed),
            ("R-6.6.4-5", RuleOutcome::Passed),
            ("R-6.6.4-6", RuleOutcome::NotApplicable),
            ("R-6.6.4-7", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.1-1", RuleOutcome::Passed),
            ("R-6.6.2.3.1-2", RuleOutcome::Passed),
            ("R-6.6.2.3.2-1", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-1", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-2", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-3", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-4", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-5", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-6", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-7", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-8", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-9", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-10", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-11", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-12", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-13", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-14", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-15", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-16", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-17", RuleOutcome::NotApplicable),
            ("R-6.6.2.3.3-18", RuleOutcome::NotApplicable),
            ("R-6.8-1", RuleOutcome::NotApplicable),
            ("R-6.8-2", RuleOutcome::NotApplicable),
            ("R-6.8-3", RuleOutcome::NotApplicable),
            ("R-6.8-4", RuleOutcome::NotApplicable),
            ("R-6.9-1", RuleOutcome::NotApplicable),
            ("R-6.9-2", RuleOutcome::NotApplicable),
            ("R-6.9-3", RuleOutcome::NotApplicable),
            ("R-6.9-4", RuleOutcome::NotApplicable),
            ("R-6.10-1", RuleOutcome::Passed),
            ("R-6.10-2", RuleOutcome::Passed),
            ("R-6.11-1", RuleOutcome::Passed),
            (
                "ISO-32000-1:2008/14.4/permanent-file-identifier",
                RuleOutcome::Passed
            ),
            (
                "ISO-19005-3:2012/6.2.8.3/jpx-embedded-icc-header",
                RuleOutcome::NotApplicable
            ),
            (
                "ISO-19005-3:2012/E.1/embedded-file-params-moddate",
                RuleOutcome::NotApplicable
            ),
            (
                "ISO-19005-3:2012/E.5/af-marked-content-point",
                RuleOutcome::NotApplicable
            ),
            (
                "ISO-19005-3:2012/B.1/revocation-signed-attribute",
                RuleOutcome::NotApplicable
            ),
            (
                "ISO-19005-3:2012/6.2.11.4.1/font-embedding-permitted",
                RuleOutcome::NotApplicable
            ),
            (
                "ISO-19005-3:2012/6.2.11.6/truetype-standard-mapping",
                RuleOutcome::NotApplicable
            ),
        ]
    );
    // Every one of the 146 rules is implemented and none fails or is
    // undecided. The supplementary checks are not counted as profile rules.
    assert_eq!(report.status, ValidationStatus::Compliant);
    assert!(report.findings.is_empty());
    assert_eq!(report.coverage.implemented, 146);
    assert_eq!(report.coverage.total_rules, 146);
    assert_eq!(report.coverage.passed, 39);
    assert_eq!(report.coverage.not_applicable, 146 - 39);
    assert_eq!(report.parsing, None);
    assert_eq!(report.profile, "PDF/A-3b");
    let supplementary: Vec<_> = report.rules.iter().filter(|r| r.supplementary).collect();
    assert_eq!(supplementary.len(), 7);
    assert_eq!(supplementary[0].clause, "6.1.3");
}

#[test]
fn metadata_without_pdfa_identification_is_not_compliant() {
    let pdf = simple(
        "/Metadata 3 0 R",
        &["stream:<x:xmpmeta/>"],
        "/ID [<01> <02>]",
    );
    let report = validate_pdfa3b(&pdf.bytes);
    assert_eq!(report.status, ValidationStatus::NonCompliant);
    let ids: Vec<_> = report.findings.iter().map(|f| f.rule_id.as_str()).collect();
    assert!(ids.contains(&"R-6.6.4-1"), "{ids:?}");
}

#[test]
fn confirmed_violations_make_the_file_non_compliant_with_locations() {
    let pdf = simple("", &[], "");
    let report = validate_pdfa3b(&pdf.bytes);
    assert_eq!(report.status, ValidationStatus::NonCompliant);
    let ids: Vec<_> = report.findings.iter().map(|f| f.rule_id.as_str()).collect();
    assert_eq!(ids, ["R-6.1.3-1", "R-6.6.2.1-1"]);
    let metadata = &report.findings[1];
    assert_eq!(metadata.clause, "6.6.2.1");
    let location = metadata.location.unwrap();
    assert_eq!(location.object, Some(strictpdf::ObjRef::new(1, 0)));
    assert!(pdf.bytes[location.span.unwrap().start..].starts_with(b"1 0 obj"));
    // The message says what this file has; the description what the rule wants.
    assert_ne!(metadata.message, metadata.description);
    let shown = metadata.to_string();
    assert!(shown.starts_with("R-6.6.2.1-1 (6.6.2.1): "), "{shown}");
    assert!(shown.contains("[object 1 0 R, bytes "), "{shown}");
}

#[test]
fn an_unparsable_body_keeps_the_header_verdict_and_nothing_else() {
    let mut pdf = simple("/Metadata 3 0 R", &["stream:x"], "/ID [<01> <02>]");
    pdf.bytes[..8].copy_from_slice(b"%PDF-2.0");
    pdf.raw(b"trailing junk");
    let report = validate_pdfa3b(&pdf.bytes);
    let outcomes = outcomes(&report);
    assert_eq!(outcomes[0], ("R-6.1.2-1", RuleOutcome::Failed));
    // The header comment is read from the bytes alone too.
    assert_eq!(outcomes[1], ("R-6.1.2-2", RuleOutcome::Passed));
    for (rule, outcome) in &outcomes[2..] {
        assert_eq!(*outcome, RuleOutcome::Indeterminate, "{rule}");
    }
    assert_eq!(report.status, ValidationStatus::NonCompliant);
    assert!(report.rules[2].reason.is_some());
    // The report says why the rest is undecided.
    assert!(
        matches!(report.parsing, Some(strictpdf::Reason::Malformed { .. })),
        "{:?}",
        report.parsing
    );
}

#[test]
fn a_parse_stop_iso_19005_names_fails_its_rule_and_leaves_the_rest_open() {
    let pdf = simple("/Metadata 3 0 R", &[XMP], "/ID [<01> <02>]");
    let at = pdf.bytes.windows(7).position(|w| w == b"stream\n").unwrap();
    let mut bytes = pdf.bytes.clone();
    bytes[at + 6] = b'\r';
    let report = validate_pdfa3b(&bytes);
    assert_eq!(report.status, ValidationStatus::NonCompliant);
    let ids: Vec<_> = report.findings.iter().map(|f| f.rule_id.as_str()).collect();
    assert_eq!(ids, ["R-6.1.7.1-2"]);
    assert_eq!(
        report.findings[0].location.unwrap().span.unwrap().start,
        at + 6
    );
    let outcome = |id: &str| {
        report
            .rules
            .iter()
            .find(|r| r.rule_id == id)
            .unwrap()
            .outcome
    };
    assert_eq!(outcome("R-6.1.7.1-1"), RuleOutcome::Indeterminate);
    assert_eq!(outcome("R-6.6.2.1-1"), RuleOutcome::Indeterminate);
}

#[test]
fn exhausted_budget_is_indeterminate_never_a_pass() {
    let pdf = simple("/Metadata 3 0 R", &["stream:x"], "/ID [<01> <02>]");
    let report = Validator::pdfa3b()
        .with_limits(Limits::default().with_work(2))
        .validate(&pdf.bytes);
    let metadata = report.rules.iter().find(|r| r.rule_id == "R-6.6.2.1-1");
    assert_eq!(metadata.unwrap().outcome, RuleOutcome::Indeterminate);
    assert_eq!(report.status, ValidationStatus::Indeterminate);
    // Two units do not cover reading the cross-reference section: the
    // budget bounds inventory construction too.
    let limit = Some(strictpdf::Reason::LimitReached {
        resource: strictpdf::Resource::Work,
    });
    assert_eq!(metadata.unwrap().reason, limit);
    assert_eq!(report.parsing, limit);
}

#[test]
fn garbage_and_empty_input_do_not_panic() {
    for input in [&b""[..], b"%", b"%PDF-1.7", b"%PDF-1.7\n", &[0xff; 64]] {
        let report = validate_pdfa3b(input);
        assert!(!report.is_compliant());
    }
}

/// The shape of the 3.9 MB, 40k-object `isartor-6-1-12-t01-fail-a.pdf`
/// (too large to commit): many small objects and more than a handful of
/// Flate streams. Each stream decode used to reserve its worst case (twice
/// the 16 MiB stream limit) from the default work budget, so the eighth
/// stream ran it out and rules went Indeterminate. DESIGN_RATIONALE §2.3.
#[test]
fn a_large_file_with_many_flate_streams_fits_the_default_limits() {
    use std::io::Write;
    use test_pdf::{E, Pdf, zero};

    const PAGES: u32 = 40;
    const FILLER: u32 = 40_000;
    let mut pdf = Pdf::new();
    let mut entries = vec![zero()];
    let kids: Vec<String> = (0..PAGES).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    entries.push((
        1,
        E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R /Metadata 3 0 R >>")),
    ));
    entries.push((
        2,
        E::Used(pdf.obj(
            2,
            &format!(
                "<< /Type /Pages /Kids [{}] /Count {PAGES} >>",
                kids.join(" ")
            ),
        )),
    ));
    let xmp = XMP.strip_prefix("stream:").unwrap();
    entries.push((
        3,
        E::Used(pdf.stream_obj(3, "/Type /Metadata /Subtype /XML", xmp.as_bytes())),
    ));
    for i in 0..PAGES {
        let page = 4 + 2 * i;
        entries.push((
            page,
            E::Used(pdf.obj(
                page,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Contents {} 0 R >>",
                    page + 1
                ),
            )),
        ));
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(b"q 1 0 0 1 0 0 cm Q\n").unwrap();
        let content = encoder.finish().unwrap();
        entries.push((
            page + 1,
            E::Used(pdf.stream_obj(page + 1, "/Filter /FlateDecode", &content)),
        ));
    }
    let first_filler = 4 + 2 * PAGES;
    for number in first_filler..first_filler + FILLER {
        entries.push((
            number,
            E::Used(pdf.obj(number, &format!("[{number} (unreferenced filler)]"))),
        ));
    }
    let size = entries.len();
    pdf.classic(
        &entries,
        &format!("/Size {size} /Root 1 0 R /ID [<01> <02>]"),
    );

    let report = validate_pdfa3b(&pdf.bytes);
    let undecided: Vec<_> = report
        .rules
        .iter()
        .filter(|r| r.outcome == RuleOutcome::Indeterminate)
        .map(|r| (r.rule_id.as_str(), r.reason.clone()))
        .collect();
    assert_eq!(undecided, []);
    assert_eq!(
        report.status,
        ValidationStatus::Compliant,
        "{:?}",
        report.findings
    );
}

/// A file over 16 MiB whose objects are all small used to be Indeterminate
/// ("input length limit exceeded"): the parser's fragment limit was applied
/// to the whole file. The file's length is no parse limit.
#[test]
fn files_larger_than_16_mib_are_validated() {
    use test_pdf::{E, Pdf, zero};

    let mut pdf = Pdf::new();
    pdf.raw(format!("%{}\n", "x".repeat(17 * 1024 * 1024)).as_bytes());
    let xmp = XMP.strip_prefix("stream:").unwrap();
    let entries = [
        zero(),
        (
            1,
            E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R /Metadata 3 0 R >>")),
        ),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>")),
        ),
        (3, E::Used(pdf.stream_obj(3, "", xmp.as_bytes()))),
    ];
    pdf.classic(&entries, "/Size 4 /Root 1 0 R /ID [<01> <02>]");
    assert!(pdf.bytes.len() > 17 * 1024 * 1024);
    let report = validate_pdfa3b(&pdf.bytes);
    assert_eq!(report.status, ValidationStatus::Compliant, "{report:?}");
}

/// A file of short comment lines needs far more inventory than input; the
/// retained-bytes limit bounds it and the result is Indeterminate.
#[test]
fn inventory_memory_counts_against_the_retained_limit() {
    use test_pdf::{E, Pdf, zero};

    let mut pdf = Pdf::new();
    pdf.raw(&b"%\n".repeat(64 * 1024));
    let entries = [
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>")),
        ),
    ];
    pdf.classic(&entries, "/Size 3 /Root 1 0 R /ID [<01> <02>]");
    let report = Validator::pdfa3b()
        .with_limits(Limits::default().with_retained_bytes(1024 * 1024))
        .validate(&pdf.bytes);
    assert_eq!(report.status, ValidationStatus::Indeterminate);
    assert_eq!(
        report.parsing,
        Some(strictpdf::Reason::LimitReached {
            resource: strictpdf::Resource::RetainedBytes
        })
    );
    assert_eq!(
        validate_pdfa3b(&pdf.bytes).status,
        ValidationStatus::NonCompliant
    );
}

/// Each structure cap of `Limits` reaches the parser or the page-tree walk.
/// Reaching one is indeterminate with a reason, never a violation.
#[test]
fn structure_limits_are_configurable_and_reported() {
    use strictpdf::Reason;
    use test_pdf::{E, Pdf, zero};

    let pdf = simple("/Metadata 3 0 R", &[XMP], "/ID [<01> <02>]");
    let run = |limits: Limits| Validator::pdfa3b().with_limits(limits).validate(&pdf.bytes);
    let structure_limit = |report: &strictpdf::ValidationReport| match &report.parsing {
        Some(Reason::StructureLimit { detail }) => detail.clone(),
        other => panic!("{other:?}"),
    };
    for limits in [
        Limits::default().with_revisions(0),
        Limits::default().with_xref_entries(2),
    ] {
        let report = run(limits);
        assert_eq!(report.status, ValidationStatus::Indeterminate, "{report:?}");
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        let detail = structure_limit(&report);
        assert!(detail.contains("limit"), "{detail}");
    }
    // The XMP stream object is about 500 bytes.
    let report = run(Limits::default().with_object_bytes(100));
    assert_eq!(report.status, ValidationStatus::Indeterminate, "{report:?}");
    assert!(structure_limit(&report).contains("size limit"));
    assert!(report.findings.is_empty(), "{:?}", report.findings);
    assert_eq!(run(Limits::default()).status, ValidationStatus::Compliant);

    // A page tree of two pages under one node: three nodes.
    let mut pdf = Pdf::new();
    let xmp = XMP.strip_prefix("stream:").unwrap();
    let entries = [
        zero(),
        (
            1,
            E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R /Metadata 3 0 R >>")),
        ),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 2 >>")),
        ),
        (3, E::Used(pdf.stream_obj(3, "", xmp.as_bytes()))),
        (
            4,
            E::Used(pdf.obj(4, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>")),
        ),
        (
            5,
            E::Used(pdf.obj(5, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>")),
        ),
    ];
    pdf.classic(&entries, "/Size 6 /Root 1 0 R /ID [<01> <02>]");
    let run = |limits: Limits| Validator::pdfa3b().with_limits(limits).validate(&pdf.bytes);
    let full = run(Limits::default());
    assert_eq!(
        full.status,
        ValidationStatus::Compliant,
        "{:?}",
        full.findings
    );
    let report = run(Limits::default().with_page_tree_nodes(2));
    assert_eq!(report.status, ValidationStatus::Indeterminate, "{report:?}");
    let reasons: Vec<_> = report
        .rules
        .iter()
        .filter_map(|r| r.reason.as_ref())
        .collect();
    assert!(
        reasons
            .iter()
            .any(|r| matches!(r, Reason::StructureLimit { .. })),
        "{reasons:?}"
    );
    assert!(!reasons.is_empty());
}
