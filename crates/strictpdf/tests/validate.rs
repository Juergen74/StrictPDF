//! End to end: bytes in, report out, through every layer.

// Helpers outside #[test] functions are test code too.
#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf::{Limits, RuleOutcomeKind, ValidationStatus, Validator, validate_pdfa3b};
use test_pdf::simple;

fn outcomes(report: &strictpdf::ValidationReport) -> Vec<(&str, RuleOutcomeKind)> {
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
            ("R-6.1.2-1", RuleOutcomeKind::Passed),
            ("R-6.1.2-2", RuleOutcomeKind::Passed),
            ("R-6.1.3-1", RuleOutcomeKind::Passed),
            ("R-6.1.3-2", RuleOutcomeKind::Passed),
            ("R-6.1.3-3", RuleOutcomeKind::Passed),
            ("R-6.1.4-2", RuleOutcomeKind::Passed),
            ("R-6.1.6-1", RuleOutcomeKind::Passed),
            ("R-6.1.6-2", RuleOutcomeKind::Passed),
            ("R-6.1.7.1-1", RuleOutcomeKind::Passed),
            ("R-6.1.7.1-2", RuleOutcomeKind::Passed),
            ("R-6.1.7.1-3", RuleOutcomeKind::Passed),
            ("R-6.1.7.2-1", RuleOutcomeKind::Passed),
            ("R-6.1.8-1", RuleOutcomeKind::NotApplicable),
            ("R-6.1.9-1", RuleOutcomeKind::Passed),
            ("R-6.1.10-1", RuleOutcomeKind::NotApplicable),
            ("R-6.1.12-1", RuleOutcomeKind::NotApplicable),
            ("R-6.1.12-2", RuleOutcomeKind::NotApplicable),
            ("R-6.1.13-1", RuleOutcomeKind::Passed),
            ("R-6.1.13-2", RuleOutcomeKind::Passed),
            ("R-6.1.13-3", RuleOutcomeKind::Passed),
            ("R-6.1.13-4", RuleOutcomeKind::Passed),
            ("R-6.1.13-5", RuleOutcomeKind::Passed),
            ("R-6.1.13-7", RuleOutcomeKind::Passed),
            ("R-6.1.13-8", RuleOutcomeKind::NotApplicable),
            ("R-6.1.13-9", RuleOutcomeKind::NotApplicable),
            ("R-6.1.13-10", RuleOutcomeKind::NotApplicable),
            ("R-6.1.13-11", RuleOutcomeKind::NotApplicable),
            ("R-6.2.2-1", RuleOutcomeKind::Passed),
            ("R-6.2.2-2", RuleOutcomeKind::Passed),
            ("R-6.2.3-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.3-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.3-3", RuleOutcomeKind::NotApplicable),
            ("R-6.2.4.2-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.4.2-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.4.3-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.4.3-3", RuleOutcomeKind::NotApplicable),
            ("R-6.2.4.3-4", RuleOutcomeKind::NotApplicable),
            ("R-6.2.4.4-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.4.4-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.5-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.5-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.5-3", RuleOutcomeKind::NotApplicable),
            ("R-6.2.5-4", RuleOutcomeKind::NotApplicable),
            ("R-6.2.5-5", RuleOutcomeKind::NotApplicable),
            ("R-6.2.5-6", RuleOutcomeKind::NotApplicable),
            ("R-6.2.6-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8-3", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8-4", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8-5", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8.3-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8.3-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8.3-3", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8.3-4", RuleOutcomeKind::NotApplicable),
            ("R-6.2.8.3-5", RuleOutcomeKind::NotApplicable),
            ("R-6.2.9-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.9-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.9-3", RuleOutcomeKind::NotApplicable),
            ("R-6.2.10-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.10-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.2-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.2-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.2-3", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.2-4", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.2-5", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.2-6", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.2-7", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.3.1-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.3.2-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.3.3-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.3.3-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.3.3-3", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.4.1-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.4.1-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.4.2-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.4.2-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.5-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.6-1", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.6-2", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.6-3", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.6-4", RuleOutcomeKind::NotApplicable),
            ("R-6.2.11.8-1", RuleOutcomeKind::NotApplicable),
            ("R-6.3.1-1", RuleOutcomeKind::NotApplicable),
            ("R-6.3.2-1", RuleOutcomeKind::NotApplicable),
            ("R-6.3.2-2", RuleOutcomeKind::NotApplicable),
            ("R-6.3.3-1", RuleOutcomeKind::NotApplicable),
            ("R-6.3.3-2", RuleOutcomeKind::NotApplicable),
            ("R-6.3.3-3", RuleOutcomeKind::NotApplicable),
            ("R-6.3.3-4", RuleOutcomeKind::NotApplicable),
            ("R-6.4.1-1", RuleOutcomeKind::NotApplicable),
            ("R-6.4.1-2", RuleOutcomeKind::NotApplicable),
            ("R-6.4.1-3", RuleOutcomeKind::NotApplicable),
            ("R-6.4.2-1", RuleOutcomeKind::NotApplicable),
            ("R-6.4.2-2", RuleOutcomeKind::Passed),
            ("R-6.4.3-1", RuleOutcomeKind::NotApplicable),
            ("R-6.4.3-2", RuleOutcomeKind::NotApplicable),
            ("R-6.4.3-3", RuleOutcomeKind::NotApplicable),
            ("R-6.5.1-1", RuleOutcomeKind::NotApplicable),
            ("R-6.5.1-2", RuleOutcomeKind::NotApplicable),
            ("R-6.5.2-1", RuleOutcomeKind::Passed),
            ("R-6.5.2-2", RuleOutcomeKind::Passed),
            ("R-6.6.2.1-1", RuleOutcomeKind::Passed),
            ("R-6.6.2.1-2", RuleOutcomeKind::Passed),
            ("R-6.6.2.1-3", RuleOutcomeKind::Passed),
            ("R-6.6.2.1-4", RuleOutcomeKind::Passed),
            ("R-6.6.2.1-5", RuleOutcomeKind::Passed),
            ("R-6.6.4-1", RuleOutcomeKind::Passed),
            ("R-6.6.4-2", RuleOutcomeKind::Passed),
            ("R-6.6.4-3", RuleOutcomeKind::Passed),
            ("R-6.6.4-4", RuleOutcomeKind::Passed),
            ("R-6.6.4-5", RuleOutcomeKind::Passed),
            ("R-6.6.4-6", RuleOutcomeKind::NotApplicable),
            ("R-6.6.4-7", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.1-1", RuleOutcomeKind::Passed),
            ("R-6.6.2.3.1-2", RuleOutcomeKind::Passed),
            ("R-6.6.2.3.2-1", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-1", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-2", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-3", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-4", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-5", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-6", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-7", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-8", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-9", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-10", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-11", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-12", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-13", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-14", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-15", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-16", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-17", RuleOutcomeKind::NotApplicable),
            ("R-6.6.2.3.3-18", RuleOutcomeKind::NotApplicable),
            ("R-6.8-1", RuleOutcomeKind::NotApplicable),
            ("R-6.8-2", RuleOutcomeKind::NotApplicable),
            ("R-6.8-3", RuleOutcomeKind::NotApplicable),
            ("R-6.8-4", RuleOutcomeKind::NotApplicable),
            ("R-6.9-1", RuleOutcomeKind::NotApplicable),
            ("R-6.9-2", RuleOutcomeKind::NotApplicable),
            ("R-6.9-3", RuleOutcomeKind::NotApplicable),
            ("R-6.9-4", RuleOutcomeKind::NotApplicable),
            ("R-6.10-1", RuleOutcomeKind::Passed),
            ("R-6.10-2", RuleOutcomeKind::Passed),
            ("R-6.11-1", RuleOutcomeKind::Passed),
            (
                "ISO-32000-1:2008/14.4/permanent-file-identifier",
                RuleOutcomeKind::Passed
            ),
        ]
    );
    // Every one of the 146 rules is implemented and none fails or is
    // undecided. The supplementary check is not counted as a profile rule.
    assert_eq!(report.status, ValidationStatus::Compliant);
    assert!(report.findings.is_empty());
    assert_eq!(report.coverage.implemented, 146);
    assert_eq!(report.coverage.total_rules, 146);
    assert_eq!(report.coverage.passed, 40);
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
    assert_eq!(metadata.clause.as_deref(), Some("6.6.2.1"));
    let location = metadata.location.unwrap();
    assert_eq!(location.object, Some(strictpdf::ObjRef::new(1, 0)));
    assert!(pdf.bytes[location.span.unwrap().start..].starts_with(b"1 0 obj"));
}

#[test]
fn an_unparsable_body_keeps_the_header_verdict_and_nothing_else() {
    let mut pdf = simple("/Metadata 3 0 R", &["stream:x"], "/ID [<01> <02>]");
    pdf.bytes[..8].copy_from_slice(b"%PDF-2.0");
    pdf.raw(b"trailing junk");
    let report = validate_pdfa3b(&pdf.bytes);
    let outcomes = outcomes(&report);
    assert_eq!(outcomes[0], ("R-6.1.2-1", RuleOutcomeKind::Failed));
    // The header comment is read from the bytes alone too.
    assert_eq!(outcomes[1], ("R-6.1.2-2", RuleOutcomeKind::Passed));
    for (rule, outcome) in &outcomes[2..] {
        assert_eq!(*outcome, RuleOutcomeKind::Indeterminate, "{rule}");
    }
    assert_eq!(report.status, ValidationStatus::NonCompliant);
    assert!(report.rules[2].reason.is_some());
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
    assert_eq!(outcome("R-6.1.7.1-1"), RuleOutcomeKind::Indeterminate);
    assert_eq!(outcome("R-6.6.2.1-1"), RuleOutcomeKind::Indeterminate);
}

#[test]
fn exhausted_budget_is_indeterminate_never_a_pass() {
    let pdf = simple("/Metadata 3 0 R", &["stream:x"], "/ID [<01> <02>]");
    let report = Validator::pdfa3b()
        .with_limits(Limits::default().with_work(2))
        .validate(&pdf.bytes);
    let metadata = report.rules.iter().find(|r| r.rule_id == "R-6.6.2.1-1");
    assert_eq!(metadata.unwrap().outcome, RuleOutcomeKind::Indeterminate);
    assert_eq!(report.status, ValidationStatus::Indeterminate);
}

#[test]
fn garbage_and_empty_input_do_not_panic() {
    for input in [&b""[..], b"%", b"%PDF-1.7", b"%PDF-1.7\n", &[0xff; 64]] {
        let report = validate_pdfa3b(input);
        assert!(!report.is_compliant());
    }
}
