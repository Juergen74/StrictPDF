//! Output intent rules (§6.2.3), on hand-made evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    EvidenceSet, Facts, IccHeader, IntentSubtype, Observation, OutputIntentFact, OutputProfile,
};

fn rule(id: &str) -> &'static dyn Rule {
    *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap()
}

fn eval(id: &str, intents: Vec<OutputIntentFact>, completeness: Completeness) -> RuleOutcome {
    let mut set = EvidenceSet::default();
    set.output_intents = Some(Facts {
        observations: intents
            .into_iter()
            .map(|fact| Observation {
                fact,
                provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
            })
            .collect(),
        completeness,
    });
    rule(id).evaluate(&set)
}

fn incomplete() -> Completeness {
    Completeness::Incomplete(IncompleteReason::Unsupported { feature: "test" })
}

fn header(class: &[u8; 4], space: &[u8; 4], major: u8) -> IccHeader {
    IccHeader {
        version: [major, 0, 0, 0],
        device_class: *class,
        colour_space: *space,
        connection_space: *b"XYZ ",
    }
}

fn intent(subtype: &[u8], profile: Option<OutputProfile>, profile_ref: bool) -> OutputIntentFact {
    OutputIntentFact {
        index: 0,
        subtype: IntentSubtype::Name(subtype.to_vec()),
        profile,
        profile_ref,
    }
}

fn stream(num: u32, header: IccHeader) -> Option<OutputProfile> {
    Some(OutputProfile::Stream {
        reference: ObjRef { num, generation: 0 },
        header,
    })
}

#[test]
fn profile_header_rule() {
    let id = "R-6.2.3-1";
    let one = |h| {
        eval(
            id,
            vec![intent(b"GTS_PDFA1", stream(4, h), false)],
            Completeness::Complete,
        )
    };
    assert_eq!(one(header(b"prtr", b"CMYK", 2)), RuleOutcome::Passed);
    assert_eq!(one(header(b"mntr", b"RGB ", 4)), RuleOutcome::Passed);
    assert_eq!(one(header(b"mntr", b"GRAY", 4)), RuleOutcome::Passed);
    assert!(one(header(b"scnr", b"RGB ", 2)).is_failed());
    assert!(one(header(b"prtr", b"Lab ", 2)).is_failed());
    assert!(one(header(b"prtr", b"CMYK", 5)).is_failed());
    // No profile anywhere: not applicable.
    assert_eq!(
        eval(id, vec![], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
    assert_eq!(
        eval(
            id,
            vec![intent(b"GTS_PDFA1", None, false)],
            Completeness::Complete
        ),
        RuleOutcome::NotApplicable
    );
    assert!(matches!(
        eval(id, vec![], incomplete()),
        RuleOutcome::Indeterminate(_)
    ));
}

#[test]
fn shared_profile_rule() {
    let id = "R-6.2.3-2";
    let h = header(b"prtr", b"CMYK", 2);
    assert_eq!(
        eval(
            id,
            vec![
                intent(b"GTS_PDFA1", stream(4, h), false),
                intent(b"GTS_PDFX", stream(4, h), false),
                intent(b"GTS_PDFX", None, false),
            ],
            Completeness::Complete
        ),
        RuleOutcome::Passed
    );
    assert!(
        eval(
            id,
            vec![
                intent(b"GTS_PDFA1", stream(4, h), false),
                intent(b"GTS_PDFX", stream(5, h), false),
            ],
            incomplete()
        )
        .is_failed()
    );
    assert!(
        eval(
            id,
            vec![intent(
                b"GTS_PDFA1",
                Some(OutputProfile::NotIndirectStream),
                false
            )],
            Completeness::Complete
        )
        .is_failed()
    );
    assert_eq!(
        eval(id, vec![], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
}

#[test]
fn pdfx_profile_ref_rule() {
    let id = "R-6.2.3-3";
    assert!(
        eval(
            id,
            vec![intent(b"GTS_PDFX", None, true)],
            Completeness::Complete
        )
        .is_failed()
    );
    assert_eq!(
        eval(
            id,
            vec![intent(b"GTS_PDFA1", None, true)],
            Completeness::Complete
        ),
        RuleOutcome::Passed
    );
    assert_eq!(
        eval(
            id,
            vec![intent(b"GTS_PDFX", None, false)],
            Completeness::Complete
        ),
        RuleOutcome::Passed
    );
    let unknown = OutputIntentFact {
        subtype: IntentSubtype::Missing,
        ..intent(b"", None, true)
    };
    assert!(matches!(
        eval(id, vec![unknown], Completeness::Complete),
        RuleOutcome::Indeterminate(_)
    ));
    assert_eq!(
        eval(id, vec![], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
}
