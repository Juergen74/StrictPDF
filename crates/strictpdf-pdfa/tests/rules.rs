//! Rule evaluation on hand-made evidence, and status aggregation.

// Helpers outside #[test] functions are test code too.
#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, IncompleteReason, Provenance, RevisionId};
use strictpdf_pdfa::{ConformanceStatus, Profile, RuleOutcome, status};
use strictpdf_verification::{
    CatalogMetadataFact, EvidenceSet, Facts, FileId, FileIdFact, HeaderFact,
};

fn at() -> Provenance {
    Provenance::at(ByteSpan { start: 0, end: 8 })
}

fn rule(id: &str) -> &'static dyn strictpdf_pdfa::Rule {
    *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap()
}

fn with_header(fact: HeaderFact) -> EvidenceSet {
    let mut set = EvidenceSet::default();
    set.header = Some(Facts::one(fact, at()));
    set
}

fn with_id(id: FileId) -> EvidenceSet {
    let mut set = EvidenceSet::default();
    set.file_id = Some(Facts::one(
        FileIdFact {
            revision: RevisionId(0),
            id,
            indirect: Vec::new(),
        },
        at(),
    ));
    set
}

fn with_metadata(fact: CatalogMetadataFact) -> EvidenceSet {
    let mut set = EvidenceSet::default();
    set.catalog_metadata = Some(Facts::one(fact, at()));
    set
}

fn unknown() -> IncompleteReason {
    IncompleteReason::Unsupported { feature: "test" }
}

#[test]
fn profile_lists_every_rule_and_is_complete() {
    let profile = Profile::pdfa3b();
    let ids: Vec<_> = profile.rules().iter().map(|r| r.id().0).collect();
    assert_eq!(
        ids,
        [
            "R-6.1.2-1",
            "R-6.1.2-2",
            "R-6.1.3-1",
            "R-6.1.3-2",
            "R-6.1.3-3",
            "R-6.1.4-2",
            "R-6.1.6-1",
            "R-6.1.6-2",
            "R-6.1.7.1-1",
            "R-6.1.7.1-2",
            "R-6.1.7.1-3",
            "R-6.1.7.2-1",
            "R-6.1.8-1",
            "R-6.1.9-1",
            "R-6.1.10-1",
            "R-6.1.12-1",
            "R-6.1.12-2",
            "R-6.1.13-1",
            "R-6.1.13-2",
            "R-6.1.13-3",
            "R-6.1.13-4",
            "R-6.1.13-5",
            "R-6.1.13-7",
            "R-6.1.13-8",
            "R-6.1.13-9",
            "R-6.1.13-10",
            "R-6.1.13-11",
            "R-6.2.2-1",
            "R-6.2.2-2",
            "R-6.2.3-1",
            "R-6.2.3-2",
            "R-6.2.3-3",
            "R-6.2.4.2-1",
            "R-6.2.4.2-2",
            "R-6.2.4.3-2",
            "R-6.2.4.3-3",
            "R-6.2.4.3-4",
            "R-6.2.4.4-1",
            "R-6.2.4.4-2",
            "R-6.2.5-1",
            "R-6.2.5-2",
            "R-6.2.5-3",
            "R-6.2.5-4",
            "R-6.2.5-5",
            "R-6.2.5-6",
            "R-6.2.6-1",
            "R-6.2.8-1",
            "R-6.2.8-2",
            "R-6.2.8-3",
            "R-6.2.8-4",
            "R-6.2.8-5",
            "R-6.2.8.3-1",
            "R-6.2.8.3-2",
            "R-6.2.8.3-3",
            "R-6.2.8.3-4",
            "R-6.2.8.3-5",
            "R-6.2.9-1",
            "R-6.2.9-2",
            "R-6.2.9-3",
            "R-6.2.10-1",
            "R-6.2.10-2",
            "R-6.2.11.2-1",
            "R-6.2.11.2-2",
            "R-6.2.11.2-3",
            "R-6.2.11.2-4",
            "R-6.2.11.2-5",
            "R-6.2.11.2-6",
            "R-6.2.11.2-7",
            "R-6.2.11.3.1-1",
            "R-6.2.11.3.2-1",
            "R-6.2.11.3.3-1",
            "R-6.2.11.3.3-2",
            "R-6.2.11.3.3-3",
            "R-6.2.11.4.1-1",
            "R-6.2.11.4.1-2",
            "R-6.2.11.4.2-1",
            "R-6.2.11.4.2-2",
            "R-6.2.11.5-1",
            "R-6.2.11.6-1",
            "R-6.2.11.6-2",
            "R-6.2.11.6-3",
            "R-6.2.11.6-4",
            "R-6.2.11.8-1",
            "R-6.3.1-1",
            "R-6.3.2-1",
            "R-6.3.2-2",
            "R-6.3.3-1",
            "R-6.3.3-2",
            "R-6.3.3-3",
            "R-6.3.3-4",
            "R-6.4.1-1",
            "R-6.4.1-2",
            "R-6.4.1-3",
            "R-6.4.2-1",
            "R-6.4.2-2",
            "R-6.4.3-1",
            "R-6.4.3-2",
            "R-6.4.3-3",
            "R-6.5.1-1",
            "R-6.5.1-2",
            "R-6.5.2-1",
            "R-6.5.2-2",
            "R-6.6.2.1-1",
            "R-6.6.2.1-2",
            "R-6.6.2.1-3",
            "R-6.6.2.1-4",
            "R-6.6.2.1-5",
            "R-6.6.4-1",
            "R-6.6.4-2",
            "R-6.6.4-3",
            "R-6.6.4-4",
            "R-6.6.4-5",
            "R-6.6.4-6",
            "R-6.6.4-7",
            "R-6.6.2.3.1-1",
            "R-6.6.2.3.1-2",
            "R-6.6.2.3.2-1",
            "R-6.6.2.3.3-1",
            "R-6.6.2.3.3-2",
            "R-6.6.2.3.3-3",
            "R-6.6.2.3.3-4",
            "R-6.6.2.3.3-5",
            "R-6.6.2.3.3-6",
            "R-6.6.2.3.3-7",
            "R-6.6.2.3.3-8",
            "R-6.6.2.3.3-9",
            "R-6.6.2.3.3-10",
            "R-6.6.2.3.3-11",
            "R-6.6.2.3.3-12",
            "R-6.6.2.3.3-13",
            "R-6.6.2.3.3-14",
            "R-6.6.2.3.3-15",
            "R-6.6.2.3.3-16",
            "R-6.6.2.3.3-17",
            "R-6.6.2.3.3-18",
            "R-6.8-1",
            "R-6.8-2",
            "R-6.8-3",
            "R-6.8-4",
            "R-6.9-1",
            "R-6.9-2",
            "R-6.9-3",
            "R-6.9-4",
            "R-6.10-1",
            "R-6.10-2",
            "R-6.11-1",
            "ISO-32000-1:2008/14.4/permanent-file-identifier",
            "ISO-19005-3:2012/6.2.8.3/jpx-embedded-icc-header",
            "ISO-19005-3:2012/E.1/embedded-file-params-moddate",
            "ISO-19005-3:2012/E.5/af-marked-content-point",
            "ISO-19005-3:2012/B.1/revocation-signed-attribute",
            "ISO-19005-3:2012/6.2.11.4.1/font-embedding-permitted",
            "ISO-19005-3:2012/6.2.11.6/truetype-standard-mapping",
        ]
    );
    // Supplementary checks are evaluated but not counted.
    assert_eq!(profile.implemented(), 146);
    assert_eq!(profile.total_rules, 146);
    assert!(profile.is_complete());
}

#[test]
fn header_rule() {
    let r = rule("R-6.1.2-1");
    let declared = |major, minor, line_ends| HeaderFact::Declared {
        major,
        minor,
        line_ends,
    };
    assert_eq!(
        r.evaluate(&with_header(declared(1, 7, true))),
        RuleOutcome::Passed
    );
    assert_eq!(
        r.evaluate(&with_header(declared(1, 0, true))),
        RuleOutcome::Passed
    );
    for bad in [
        declared(2, 0, true),
        declared(1, 8, true),
        declared(1, 4, false),
        HeaderFact::NotAtStart,
    ] {
        let RuleOutcome::Failed(violations) = r.evaluate(&with_header(bad)) else {
            panic!("{bad:?} did not fail");
        };
        assert_eq!(violations[0].provenance, at());
    }
    let mut set = EvidenceSet::default();
    set.header = Some(Facts::unknown(unknown()));
    assert_eq!(r.evaluate(&set), RuleOutcome::Indeterminate(unknown()));
    // Missing evidence is never a pass.
    assert!(matches!(
        r.evaluate(&EvidenceSet::default()),
        RuleOutcome::Indeterminate(_)
    ));
}

#[test]
fn file_identifier_rule() {
    let r = rule("R-6.1.3-1");
    let pair = |second: &[u8]| FileId::Pair {
        first: vec![1],
        second: second.to_vec(),
    };
    assert_eq!(r.evaluate(&with_id(pair(b"x"))), RuleOutcome::Passed);
    for bad in [
        pair(b""),
        FileId::Absent { earlier: None },
        FileId::Absent {
            earlier: Some(RevisionId(0)),
        },
        FileId::NotAPairOfStrings,
    ] {
        assert!(r.evaluate(&with_id(bad.clone())).is_failed(), "{bad:?}");
    }
}

#[test]
fn catalog_metadata_rule() {
    let r = rule("R-6.6.2.1-1");
    assert_eq!(
        r.evaluate(&with_metadata(CatalogMetadataFact::Stream {
            reference: strictpdf_core::ObjRef::new(3, 0)
        })),
        RuleOutcome::Passed
    );
    assert!(
        r.evaluate(&with_metadata(CatalogMetadataFact::Absent))
            .is_failed()
    );
    assert!(
        r.evaluate(&with_metadata(CatalogMetadataFact::NotAStream {
            reference: None
        }))
        .is_failed()
    );
    assert!(matches!(
        r.evaluate(&with_metadata(CatalogMetadataFact::Duplicate)),
        RuleOutcome::Indeterminate(_)
    ));
}

#[test]
fn status_requires_complete_parsing_and_rules_or_a_proven_violation() {
    // Carried over from 0.8 `validator.rs`.
    let incomplete = Completeness::Incomplete(unknown());
    for parsing in [Completeness::Complete, incomplete] {
        for rules_complete in [false, true] {
            assert_eq!(
                status(&parsing, true, rules_complete),
                ConformanceStatus::NonCompliant
            );
            let expected = if parsing.is_complete() && rules_complete {
                ConformanceStatus::Compliant
            } else {
                ConformanceStatus::Indeterminate
            };
            assert_eq!(status(&parsing, false, rules_complete), expected);
        }
    }
}
