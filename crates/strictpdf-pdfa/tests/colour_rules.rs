//! Output intent rules (§6.2.3), on hand-made evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    CmykOverprintFact, ColourSource, ColourSpaceUse, ColourUseFact, ContentContext, DeviceFamily,
    EvidenceSet, Facts, IccHeader, IntentSubtype, ObjectShape, Observation, OutputIntentFact,
    OutputProfile, PageTransparencyFact, SpotColourFact, SpotSpace,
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
    // A profile without a readable header has no device class.
    assert!(
        eval(
            id,
            vec![intent(b"GTS_PDFA1", unreadable(4), false)],
            Completeness::Complete
        )
        .is_failed()
    );
}

fn unreadable(num: u32) -> Option<OutputProfile> {
    Some(OutputProfile::Unreadable {
        reference: ObjRef { num, generation: 0 },
        detail: "test",
    })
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
    // An unreadable profile is still an indirect stream.
    assert_eq!(
        eval(
            id,
            vec![
                intent(b"GTS_PDFA1", unreadable(4), false),
                intent(b"GTS_PDFX", stream(4, h), false),
            ],
            Completeness::Complete
        ),
        RuleOutcome::Passed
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

fn with_uses(
    uses: Vec<ColourSpaceUse>,
    intents: Vec<OutputIntentFact>,
    completeness: Completeness,
) -> EvidenceSet {
    let at = Provenance::at(ByteSpan { start: 0, end: 1 });
    let mut set = EvidenceSet::default();
    set.colour_use = Some(Facts {
        observations: uses
            .into_iter()
            .map(|space| Observation {
                fact: ColourUseFact {
                    space,
                    source: ColourSource::ColourOperator,
                    context: ContentContext::Page { index: 0 },
                },
                provenance: at,
            })
            .collect(),
        completeness,
    });
    set.output_intents = Some(Facts {
        observations: intents
            .into_iter()
            .map(|fact| Observation {
                fact,
                provenance: at,
            })
            .collect(),
        completeness: Completeness::Complete,
    });
    set
}

#[test]
fn device_colour_rules() {
    let rgb_intent = || {
        vec![intent(
            b"GTS_PDFA1",
            stream(9, header(b"mntr", b"RGB ", 2)),
            false,
        )]
    };
    let cmyk_intent = || {
        vec![intent(
            b"GTS_PDFA1",
            stream(9, header(b"prtr", b"CMYK", 2)),
            false,
        )]
    };
    let dev = ColourSpaceUse::Device;
    let check = |id: &str, set: &EvidenceSet| rule(id).evaluate(set);

    let rgb = with_uses(
        vec![dev(DeviceFamily::Rgb)],
        rgb_intent(),
        Completeness::Complete,
    );
    assert_eq!(check("R-6.2.4.3-2", &rgb), RuleOutcome::Passed);
    assert_eq!(check("R-6.2.4.3-3", &rgb), RuleOutcome::NotApplicable);
    let rgb = with_uses(
        vec![dev(DeviceFamily::Rgb)],
        cmyk_intent(),
        Completeness::Complete,
    );
    assert!(check("R-6.2.4.3-2", &rgb).is_failed());
    let rgb = with_uses(vec![dev(DeviceFamily::Rgb)], vec![], incomplete());
    assert!(check("R-6.2.4.3-2", &rgb).is_failed());
    // The PDF/A intent's profile has no readable header: no output
    // colour space, even when a later intent has one.
    let mut unreadable_first = vec![intent(b"GTS_PDFA1", unreadable(8), false)];
    unreadable_first.extend(rgb_intent());
    let rgb = with_uses(
        vec![dev(DeviceFamily::Rgb)],
        unreadable_first,
        Completeness::Complete,
    );
    assert!(check("R-6.2.4.3-2", &rgb).is_failed());

    let cmyk = with_uses(
        vec![dev(DeviceFamily::Cmyk)],
        cmyk_intent(),
        Completeness::Complete,
    );
    assert_eq!(check("R-6.2.4.3-3", &cmyk), RuleOutcome::Passed);
    // A GTS_PDFX intent is not the PDF/A output intent.
    let pdfx = vec![intent(
        b"GTS_PDFX",
        stream(9, header(b"prtr", b"CMYK", 2)),
        false,
    )];
    let cmyk = with_uses(vec![dev(DeviceFamily::Cmyk)], pdfx, Completeness::Complete);
    assert!(check("R-6.2.4.3-3", &cmyk).is_failed());

    let gray = with_uses(
        vec![dev(DeviceFamily::Gray)],
        cmyk_intent(),
        Completeness::Complete,
    );
    assert_eq!(check("R-6.2.4.3-4", &gray), RuleOutcome::Passed);
    let gray = with_uses(
        vec![dev(DeviceFamily::Gray)],
        vec![],
        Completeness::Complete,
    );
    assert!(check("R-6.2.4.3-4", &gray).is_failed());

    let none = with_uses(vec![], vec![], Completeness::Complete);
    for id in ["R-6.2.4.3-2", "R-6.2.4.3-3", "R-6.2.4.3-4", "R-6.2.4.2-1"] {
        assert_eq!(check(id, &none), RuleOutcome::NotApplicable, "{id}");
    }
    let unknown = with_uses(vec![], vec![], incomplete());
    assert!(matches!(
        check("R-6.2.4.3-2", &unknown),
        RuleOutcome::Indeterminate(_)
    ));
}

#[test]
fn input_profile_rule() {
    let icc = |class: &[u8; 4], space: &[u8; 4], major| ColourSpaceUse::IccBased {
        profile: ObjRef {
            num: 5,
            generation: 0,
        },
        header: header(class, space, major),
        components: Some(3),
    };
    let eval = |space| {
        rule("R-6.2.4.2-1").evaluate(&with_uses(vec![space], vec![], Completeness::Complete))
    };
    for ok in [
        icc(b"scnr", b"RGB ", 2),
        icc(b"mntr", b"RGB ", 4),
        icc(b"prtr", b"CMYK", 2),
        icc(b"spac", b"Lab ", 4),
        icc(b"mntr", b"GRAY", 2),
    ] {
        assert_eq!(eval(ok), RuleOutcome::Passed);
    }
    assert!(eval(icc(b"link", b"RGB ", 2)).is_failed());
    assert!(eval(icc(b"mntr", b"XYZ ", 2)).is_failed());
    assert!(eval(icc(b"mntr", b"RGB ", 5)).is_failed());
    assert_eq!(
        eval(ColourSpaceUse::Device(DeviceFamily::Rgb)),
        RuleOutcome::NotApplicable
    );
}

fn with_spots(spaces: Vec<SpotSpace>, completeness: Completeness) -> EvidenceSet {
    let mut set = EvidenceSet::default();
    set.spot_colours = Some(Facts {
        observations: spaces
            .into_iter()
            .map(|space| Observation {
                fact: SpotColourFact {
                    space,
                    context: ContentContext::Page { index: 0 },
                },
                provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
            })
            .collect(),
        completeness,
    });
    set
}

fn names(list: &[&str]) -> Vec<Vec<u8>> {
    list.iter().map(|n| n.as_bytes().to_vec()).collect()
}

fn device_n(colorants: &[&str], described: &[&str]) -> SpotSpace {
    SpotSpace::DeviceN {
        components: colorants.len(),
        colorants: names(colorants),
        described: names(described),
    }
}

fn separation(name: &str, alternate: Option<&str>, tint: Option<&str>) -> SpotSpace {
    let shape = |n: Option<&str>| n.map(|n| ObjectShape::Name(n.as_bytes().to_vec()));
    SpotSpace::Separation {
        name: name.as_bytes().to_vec(),
        alternate: shape(alternate),
        tint_transform: shape(tint),
    }
}

#[test]
fn devicen_colorants_rule() {
    let r = rule("R-6.2.4.4-1");
    let complete = || Completeness::Complete;
    let outcome = |spaces, completeness| r.evaluate(&with_spots(spaces, completeness));
    assert_eq!(outcome(vec![], complete()), RuleOutcome::NotApplicable);
    assert_eq!(
        outcome(vec![separation("S", Some("A"), Some("T"))], complete()),
        RuleOutcome::NotApplicable
    );
    // Process colorants and None need no description.
    assert_eq!(
        outcome(
            vec![device_n(&["Cyan", "Black", "None", "Spot"], &["Spot"])],
            complete()
        ),
        RuleOutcome::Passed
    );
    let RuleOutcome::Failed(violations) =
        outcome(vec![device_n(&["Cy", "Spot"], &["Spot"])], incomplete())
    else {
        panic!("expected a failure");
    };
    assert!(violations[0].message.contains("/Cy"), "{violations:?}");
    assert!(matches!(
        outcome(vec![device_n(&["Spot"], &["Spot"])], incomplete()),
        RuleOutcome::Indeterminate(_)
    ));
}

#[test]
fn separation_consistency_rule() {
    let r = rule("R-6.2.4.4-2");
    let complete = || Completeness::Complete;
    let outcome = |spaces, completeness| r.evaluate(&with_spots(spaces, completeness));
    assert_eq!(
        outcome(vec![device_n(&["S"], &[])], complete()),
        RuleOutcome::NotApplicable
    );
    assert_eq!(
        outcome(
            vec![
                separation("S", Some("A"), Some("T")),
                separation("S", Some("A"), Some("T")),
                separation("Other", Some("B"), Some("T")),
            ],
            complete()
        ),
        RuleOutcome::Passed
    );
    let RuleOutcome::Failed(violations) = outcome(
        vec![
            separation("S", Some("A"), Some("T")),
            separation("Other", Some("B"), Some("T")),
            separation("S", Some("A"), Some("U")),
            separation("S", Some("B"), Some("T")),
        ],
        complete(),
    ) else {
        panic!("expected a failure");
    };
    assert_eq!(violations.len(), 1);
    assert!(violations[0].message.contains("/S "), "{violations:?}");
    // An unread definition leaves the name undecided.
    assert!(matches!(
        outcome(
            vec![
                separation("S", Some("A"), Some("T")),
                separation("S", None, Some("T")),
            ],
            complete()
        ),
        RuleOutcome::Indeterminate(_)
    ));
    assert!(matches!(
        outcome(vec![separation("S", Some("A"), Some("T"))], incomplete()),
        RuleOutcome::Indeterminate(_)
    ));
}

#[test]
fn devicen_component_limit_rule() {
    let r = rule("R-6.1.13-9");
    let many: Vec<String> = (0..33).map(|i| format!("C{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let outcome = |spaces| r.evaluate(&with_spots(spaces, Completeness::Complete));
    assert_eq!(outcome(vec![]), RuleOutcome::NotApplicable);
    assert_eq!(
        outcome(vec![device_n(&many[..32], &[])]),
        RuleOutcome::Passed
    );
    assert!(matches!(
        outcome(vec![device_n(&many, &[])]),
        RuleOutcome::Failed(_)
    ));
}

#[test]
fn page_group_colour_space_rule() {
    let r = rule("R-6.2.10-2");
    let eval = |pages: &[(bool, bool)], intents: Vec<OutputIntentFact>, known: Completeness| {
        let mut set = EvidenceSet::default();
        set.page_transparency = Some(Facts {
            observations: pages
                .iter()
                .enumerate()
                .map(|(page, &(transparency, group_colour_space))| Observation {
                    fact: PageTransparencyFact {
                        page,
                        transparency,
                        group_colour_space,
                    },
                    provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
                })
                .collect(),
            completeness: Completeness::Complete,
        });
        set.output_intents = Some(Facts {
            observations: intents
                .into_iter()
                .map(|fact| Observation {
                    fact,
                    provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
                })
                .collect(),
            completeness: known,
        });
        r.evaluate(&set)
    };
    let pdfa = || {
        vec![intent(
            b"GTS_PDFA1",
            stream(9, header(b"prtr", b"CMYK", 4)),
            false,
        )]
    };
    let bare = [(false, false), (true, true), (true, false)];
    match eval(&bare, vec![], Completeness::Complete) {
        RuleOutcome::Failed(v) => assert_eq!(v.len(), 1),
        other => panic!("expected Failed, got {other:?}"),
    }
    assert_eq!(
        eval(&bare, pdfa(), Completeness::Complete),
        RuleOutcome::Passed
    );
    // An intent that is not GTS_PDFA1 does not help.
    assert!(
        eval(
            &bare,
            vec![intent(
                b"GTS_PDFX",
                stream(9, header(b"prtr", b"CMYK", 4)),
                false
            )],
            Completeness::Complete
        )
        .is_failed()
    );
    // Unknown intents: a page that would fail is undecided.
    assert!(matches!(
        eval(&bare, vec![], incomplete()),
        RuleOutcome::Indeterminate(_)
    ));
    assert_eq!(
        eval(&[(false, false), (true, true)], vec![], incomplete()),
        RuleOutcome::Passed
    );
    assert_eq!(
        eval(&[], vec![], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
}

#[test]
fn cmyk_overprint_mode_rule() {
    let r = rule("R-6.2.4.2-2");
    let eval = |sides: &[(bool, i64)]| {
        let mut set = EvidenceSet::default();
        set.cmyk_overprint = Some(Facts {
            observations: sides
                .iter()
                .map(|&(overprint, mode)| Observation {
                    fact: CmykOverprintFact {
                        context: ContentContext::Page { index: 0 },
                        profile: ObjRef {
                            num: 6,
                            generation: 0,
                        },
                        stroke: false,
                        overprint,
                        mode,
                    },
                    provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
                })
                .collect(),
            completeness: Completeness::Complete,
        });
        r.evaluate(&set)
    };
    assert_eq!(eval(&[]), RuleOutcome::NotApplicable);
    assert_eq!(eval(&[(true, 0), (false, 1)]), RuleOutcome::Passed);
    assert!(eval(&[(true, 0), (true, 1)]).is_failed());
}
