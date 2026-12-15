//! Permission and signature rules (§6.1.12, §6.4.3), on hand-made
//! evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    EvidenceSet, ExpectedByteRange, Facts, Observation, PermissionsFact, PkcsData, SignatureFact,
};

fn rule(id: &str) -> &'static dyn Rule {
    *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap()
}

fn many<T>(facts: Vec<T>, completeness: Completeness) -> Facts<T> {
    Facts {
        observations: facts
            .into_iter()
            .map(|fact| Observation {
                fact,
                provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
            })
            .collect(),
        completeness,
    }
}

fn incomplete() -> Completeness {
    Completeness::Incomplete(IncompleteReason::Unsupported { feature: "test" })
}

fn keys(list: &[&str]) -> Vec<Vec<u8>> {
    list.iter().map(|k| k.as_bytes().to_vec()).collect()
}

fn located(range: [u64; 4], end_of_line: u64, at_file_end: bool) -> ExpectedByteRange {
    ExpectedByteRange::Located {
        range,
        end_of_line,
        at_file_end,
    }
}

fn signature() -> SignatureFact {
    SignatureFact {
        object: Some(ObjRef {
            num: 6,
            generation: 0,
        }),
        byte_range: Some([0, 100, 200, 50]),
        expected: located([0, 100, 200, 50], 1, true),
        contents: Some(PkcsData::Parsed {
            signer_infos: 1,
            certificates: 1,
            unsigned_revocation: false,
        }),
        references: vec![],
    }
}

fn with(
    permissions: Option<Facts<PermissionsFact>>,
    signatures: Vec<SignatureFact>,
) -> EvidenceSet {
    let mut set = EvidenceSet::default();
    set.permissions = permissions;
    set.signatures = Some(many(signatures, Completeness::Complete));
    set
}

#[test]
fn permission_keys_rule() {
    let r = rule("R-6.1.12-1");
    let eval = |list: Vec<&[&str]>, c| {
        let mut set = EvidenceSet::default();
        set.permissions = Some(many(
            list.into_iter()
                .map(|k| PermissionsFact { keys: keys(k) })
                .collect(),
            c,
        ));
        r.evaluate(&set)
    };
    assert_eq!(
        eval(vec![], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
    assert_eq!(
        eval(vec![&["UR3", "DocMDP"]], Completeness::Complete),
        RuleOutcome::Passed
    );
    let RuleOutcome::Failed(violations) = eval(vec![&["UR3", "UR"]], incomplete()) else {
        panic!("expected a failure");
    };
    assert!(violations[0].message.contains("/UR"));
}

#[test]
fn signature_reference_digest_rule() {
    let r = rule("R-6.1.12-2");
    let perms = |list: &[&str], c| Some(many(vec![PermissionsFact { keys: keys(list) }], c));
    let mut digest = signature();
    digest.references = vec![keys(&["TransformMethod", "DigestMethod"])];
    let mut plain = signature();
    plain.references = vec![keys(&["TransformMethod"])];
    assert_eq!(
        r.evaluate(&with(
            perms(&["DocMDP"], Completeness::Complete),
            vec![signature()]
        )),
        RuleOutcome::NotApplicable
    );
    assert_eq!(
        r.evaluate(&with(
            perms(&["DocMDP"], Completeness::Complete),
            vec![plain]
        )),
        RuleOutcome::Passed
    );
    assert_eq!(
        r.evaluate(&with(
            perms(&["UR3"], Completeness::Complete),
            vec![digest.clone()]
        )),
        RuleOutcome::Passed
    );
    assert!(matches!(
        r.evaluate(&with(
            perms(&["DocMDP"], Completeness::Complete),
            vec![digest.clone()]
        )),
        RuleOutcome::Failed(_)
    ));
    // Permissions unknown: digest keys leave it undecided.
    assert!(matches!(
        r.evaluate(&with(perms(&[], incomplete()), vec![digest])),
        RuleOutcome::Indeterminate(_)
    ));
}

#[test]
fn byte_range_rule() {
    let r = rule("R-6.4.3-1");
    let eval = |fact: SignatureFact| r.evaluate(&with(None, vec![fact]));
    assert_eq!(r.evaluate(&with(None, vec![])), RuleOutcome::NotApplicable);
    assert_eq!(eval(signature()), RuleOutcome::Passed);
    let mut shifted = signature();
    shifted.byte_range = Some([0, 101, 200, 50]);
    assert!(matches!(eval(shifted), RuleOutcome::Failed(_)));
    // At the end of the file the last length must be exact.
    let mut short = signature();
    short.byte_range = Some([0, 100, 200, 49]);
    assert!(matches!(eval(short.clone()), RuleOutcome::Failed(_)));
    // Before more bytes, the end-of-line marker may be left out.
    short.expected = located([0, 100, 200, 50], 1, false);
    assert_eq!(eval(short), RuleOutcome::Passed);
    let mut missing = signature();
    missing.byte_range = None;
    assert!(matches!(eval(missing), RuleOutcome::Failed(_)));
    let mut no_contents = signature();
    no_contents.expected = ExpectedByteRange::NoContents;
    assert!(matches!(eval(no_contents), RuleOutcome::Failed(_)));
    let mut compressed = signature();
    compressed.expected = ExpectedByteRange::Compressed;
    assert!(matches!(eval(compressed), RuleOutcome::Indeterminate(_)));
}

#[test]
fn pkcs_rules() {
    let certificate = rule("R-6.4.3-2");
    let signers = rule("R-6.4.3-3");
    let eval = |r: &dyn Rule, contents| {
        let mut fact = signature();
        fact.contents = contents;
        r.evaluate(&with(None, vec![fact]))
    };
    for r in [certificate, signers] {
        assert_eq!(eval(r, None), RuleOutcome::NotApplicable);
        assert_eq!(
            eval(
                r,
                Some(PkcsData::Parsed {
                    signer_infos: 1,
                    certificates: 2,
                    unsigned_revocation: false,
                })
            ),
            RuleOutcome::Passed
        );
        assert!(matches!(
            eval(r, Some(PkcsData::Unreadable)),
            RuleOutcome::Failed(_)
        ));
    }
    assert!(matches!(
        eval(
            certificate,
            Some(PkcsData::Parsed {
                signer_infos: 1,
                certificates: 0,
                unsigned_revocation: false,
            })
        ),
        RuleOutcome::Failed(_)
    ));
    assert!(matches!(
        eval(
            signers,
            Some(PkcsData::Parsed {
                signer_infos: 2,
                certificates: 1,
                unsigned_revocation: false,
            })
        ),
        RuleOutcome::Failed(_)
    ));
}
