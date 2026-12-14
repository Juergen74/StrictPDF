//! Rules over the syntax census (§6.1.6, §6.1.13), on hand-made evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, IncompleteReason, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    ContentContext, EvidenceSet, Facts, Observation, PageBox, PageBoxFact, SpotColourFact,
    SpotSpace, StructureNameFact, StructureNameRole, SyntaxNote,
};

fn rule(id: &str) -> &'static dyn Rule {
    *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap()
}

fn eval(id: &str, notes: Vec<SyntaxNote>, completeness: Completeness) -> RuleOutcome {
    let mut set = EvidenceSet::default();
    set.object_syntax = Some(Facts {
        observations: notes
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

#[test]
fn each_rule_fails_on_its_own_note_only() {
    let cases = [
        ("R-6.1.6-1", SyntaxNote::OddHexString),
        ("R-6.1.6-2", SyntaxNote::NonHexCharacters { count: 1 }),
        (
            "R-6.1.13-1",
            SyntaxNote::IntegerBeyond32Bits {
                spelling: b"2147483648".to_vec(),
            },
        ),
        (
            "R-6.1.13-2",
            SyntaxNote::RealTooLarge {
                spelling: b"4e38".to_vec(),
            },
        ),
        ("R-6.1.13-3", SyntaxNote::LongString { length: 32_768 }),
        ("R-6.1.13-4", SyntaxNote::LongName { length: 128 }),
        (
            "R-6.1.13-5",
            SyntaxNote::RealTooSmall {
                spelling: b"1e-39".to_vec(),
            },
        ),
    ];
    for (id, note) in &cases {
        // A complete census without notes is a pass.
        assert_eq!(
            eval(id, vec![], Completeness::Complete),
            RuleOutcome::Passed
        );
        assert!(matches!(
            eval(id, vec![], incomplete()),
            RuleOutcome::Indeterminate(_)
        ));
        // Its own note fails, even with incomplete evidence.
        assert!(
            eval(id, vec![note.clone()], incomplete()).is_failed(),
            "{id}"
        );
        // Other notes do not concern it.
        for (other, note) in &cases {
            if other != id {
                assert_eq!(
                    eval(id, vec![note.clone()], Completeness::Complete),
                    RuleOutcome::Passed,
                    "{id} on {other}"
                );
            }
        }
        let utf8 = SyntaxNote::NameNotUtf8 {
            name: b"\xff".to_vec(),
        };
        assert_eq!(
            eval(id, vec![utf8], Completeness::Complete),
            RuleOutcome::Passed
        );
    }
}

#[test]
fn page_boundary_rule() {
    let r = rule("R-6.1.13-11");
    let eval = |boxes: Vec<Option<[&str; 4]>>| {
        let mut set = EvidenceSet::default();
        set.page_boxes = Some(Facts {
            observations: boxes
                .into_iter()
                .map(|corners| Observation {
                    fact: PageBoxFact {
                        page: 0,
                        kind: PageBox::Media,
                        corners: corners.map(|c| c.map(str::to_owned)),
                    },
                    provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
                })
                .collect(),
            completeness: Completeness::Complete,
        });
        r.evaluate(&set)
    };
    assert_eq!(eval(vec![]), RuleOutcome::NotApplicable);
    assert_eq!(
        eval(vec![
            Some(["0", "0", "3", "14400"]),
            Some(["10", "10", "7", "-1"])
        ]),
        RuleOutcome::Passed
    );
    for bad in [
        Some(["0", "0", "2.9", "100"]),
        Some(["0", "0", "100", "14400.5"]),
        None,
    ] {
        assert!(matches!(eval(vec![bad]), RuleOutcome::Failed(_)), "{bad:?}");
    }
}

#[test]
fn unicode_names_are_checked_across_fonts_colorants_and_structure() {
    let r = rule("R-6.1.8-1");
    let at = || Provenance::at(ByteSpan { start: 0, end: 1 });
    let eval = |spots: Vec<SpotSpace>, structure: Vec<&[u8]>, completeness: Completeness| {
        let mut set = EvidenceSet::default();
        set.fonts = Some(Facts {
            observations: vec![],
            completeness: Completeness::Complete,
        });
        set.spot_colours = Some(Facts {
            observations: spots
                .into_iter()
                .map(|space| Observation {
                    fact: SpotColourFact {
                        space,
                        context: ContentContext::Page { index: 0 },
                    },
                    provenance: at(),
                })
                .collect(),
            completeness: Completeness::Complete,
        });
        set.structure_names = Some(Facts {
            observations: structure
                .into_iter()
                .map(|name| Observation {
                    fact: StructureNameFact {
                        role: StructureNameRole::ElementType,
                        name: name.to_vec(),
                    },
                    provenance: at(),
                })
                .collect(),
            completeness,
        });
        r.evaluate(&set)
    };
    let separation = |name: &[u8]| SpotSpace::Separation {
        name: name.to_vec(),
        alternate: None,
        tint_transform: None,
    };
    assert_eq!(
        eval(vec![], vec![], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
    assert_eq!(
        eval(
            vec![separation("Grün".as_bytes())],
            vec![b"P"],
            Completeness::Complete
        ),
        RuleOutcome::Passed
    );
    let gap = Completeness::Incomplete(IncompleteReason::Unsupported { feature: "test" });
    assert!(matches!(
        eval(vec![], vec![b"P"], gap.clone()),
        RuleOutcome::Indeterminate(_)
    ));
    // A violation in one family stands even when another is incomplete.
    match eval(vec![separation(b"Gr\xFCn")], vec![b"Sect\xC3"], gap) {
        RuleOutcome::Failed(violations) => assert_eq!(violations.len(), 2),
        other => panic!("expected Failed, got {other:?}"),
    }
}
