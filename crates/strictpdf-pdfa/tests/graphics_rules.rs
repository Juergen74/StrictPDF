//! Rules over graphics state, rendering intent and XObject facts (§6.2.5,
//! §6.2.6, §6.2.8, §6.2.9, §6.2.10), on hand-made evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    EvidenceSet, ExtGStateFact, Facts, FormEntries, HalftoneFact, IccHeader, ImageEntries,
    ImageRole, IntentSource, JpxData, JpxHeader, NameEntry, Observation, RenderingIntentFact,
    XObjectFact,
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

fn name(n: &str) -> NameEntry {
    NameEntry::Name(n.as_bytes().to_vec())
}

const OBJECT: ObjRef = ObjRef {
    num: 7,
    generation: 0,
};

fn image(role: ImageRole) -> XObjectFact {
    XObjectFact {
        object: OBJECT,
        subtype: name("Image"),
        opi: false,
        alternates: false,
        image: Some(ImageEntries {
            role,
            interpolate: false,
            bits_per_component: Some(8),
            has_colour_space: false,
            jpx: None,
        }),
        form: None,
    }
}

fn form() -> XObjectFact {
    XObjectFact {
        object: OBJECT,
        subtype: name("Form"),
        opi: false,
        alternates: false,
        image: None,
        form: Some(FormEntries {
            subtype2: NameEntry::Absent,
            postscript: false,
            reference: false,
        }),
    }
}

fn state() -> ExtGStateFact {
    ExtGStateFact {
        object: Some(OBJECT),
        transfer: false,
        transfer2: None,
        halftone_phase: false,
        blend_mode: None,
        halftones: Vec::new(),
    }
}

fn on_xobjects(id: &str, facts: Vec<XObjectFact>, completeness: Completeness) -> RuleOutcome {
    let mut set = EvidenceSet::default();
    set.xobjects = Some(many(facts, completeness));
    // R-6.2.8-3 also reads inline images; there are none.
    set.inline_images = Some(many(vec![], Completeness::Complete));
    rule(id).evaluate(&set)
}

fn on_states(id: &str, facts: Vec<ExtGStateFact>, completeness: Completeness) -> RuleOutcome {
    let mut set = EvidenceSet::default();
    set.ext_gstates = Some(many(facts, completeness));
    rule(id).evaluate(&set)
}

fn xobject_passes(id: &str, x: XObjectFact) -> bool {
    match on_xobjects(id, vec![x], Completeness::Complete) {
        RuleOutcome::Passed => true,
        RuleOutcome::Failed(_) => false,
        other => panic!("{id}: {other:?}"),
    }
}

fn state_passes(id: &str, s: ExtGStateFact) -> bool {
    match on_states(id, vec![s], Completeness::Complete) {
        RuleOutcome::Passed => true,
        RuleOutcome::Failed(_) => false,
        other => panic!("{id}: {other:?}"),
    }
}

#[test]
fn transfer_functions_and_halftone_phase() {
    assert!(state_passes("R-6.2.5-1", state()));
    assert!(!state_passes(
        "R-6.2.5-1",
        ExtGStateFact {
            transfer: true,
            ..state()
        }
    ));
    assert!(state_passes("R-6.2.5-2", state()));
    assert!(state_passes(
        "R-6.2.5-2",
        ExtGStateFact {
            transfer2: Some(name("Default")),
            ..state()
        }
    ));
    assert!(!state_passes(
        "R-6.2.5-2",
        ExtGStateFact {
            transfer2: Some(NameEntry::Malformed),
            ..state()
        }
    ));
    assert!(!state_passes(
        "R-6.2.5-3",
        ExtGStateFact {
            halftone_phase: true,
            ..state()
        }
    ));
    // No graphics states at all: nothing to check.
    assert_eq!(
        on_states("R-6.2.5-1", vec![], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
    assert!(matches!(
        on_states("R-6.2.5-1", vec![state()], incomplete()),
        RuleOutcome::Indeterminate(_)
    ));
}

#[test]
fn rendering_intents() {
    let intent = |n: &str| RenderingIntentFact {
        intent: n.as_bytes().to_vec(),
        source: IntentSource::Operator,
    };
    let evaluate = |facts| {
        let mut set = EvidenceSet::default();
        set.rendering_intents = Some(many(facts, Completeness::Complete));
        rule("R-6.2.6-1").evaluate(&set)
    };
    assert_eq!(
        evaluate(vec![intent("Perceptual"), intent("Saturation")]),
        RuleOutcome::Passed
    );
    assert!(matches!(
        evaluate(vec![intent("Perceptual"), intent("Vivid")]),
        RuleOutcome::Failed(_)
    ));
    assert_eq!(evaluate(vec![]), RuleOutcome::NotApplicable);
}

#[test]
fn image_entries() {
    let plain = image(ImageRole::XObject);
    for id in ["R-6.2.8-1", "R-6.2.8-2", "R-6.2.8-3", "R-6.2.8-4"] {
        assert!(xobject_passes(id, plain.clone()), "{id}");
    }
    assert!(!xobject_passes(
        "R-6.2.8-1",
        XObjectFact {
            alternates: true,
            ..plain.clone()
        }
    ));
    assert!(!xobject_passes(
        "R-6.2.8-2",
        XObjectFact {
            opi: true,
            ..plain.clone()
        }
    ));
    let with = |entries: ImageEntries| XObjectFact {
        image: Some(entries),
        ..plain.clone()
    };
    assert!(!xobject_passes(
        "R-6.2.8-3",
        with(ImageEntries {
            role: ImageRole::SoftMask,
            interpolate: true,
            bits_per_component: Some(8),
            has_colour_space: false,
            jpx: None,
        })
    ));
    assert!(!xobject_passes(
        "R-6.2.8-4",
        with(ImageEntries {
            role: ImageRole::XObject,
            interpolate: false,
            bits_per_component: Some(3),
            has_colour_space: false,
            jpx: None,
        })
    ));
    // The bit-depth rule is about image XObjects, not their masks.
    assert!(xobject_passes(
        "R-6.2.8-4",
        with(ImageEntries {
            role: ImageRole::SoftMask,
            interpolate: false,
            bits_per_component: Some(3),
            has_colour_space: false,
            jpx: None,
        })
    ));
    // Forms alone make image rules not applicable.
    assert_eq!(
        on_xobjects("R-6.2.8-1", vec![form()], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
}

#[test]
fn stencil_masks() {
    let mask = |bpc| XObjectFact {
        image: Some(ImageEntries {
            role: ImageRole::Mask,
            interpolate: false,
            bits_per_component: bpc,
            has_colour_space: false,
            jpx: None,
        }),
        ..image(ImageRole::Mask)
    };
    assert!(xobject_passes("R-6.2.8-5", mask(Some(1))));
    assert!(xobject_passes("R-6.2.8-5", mask(None)));
    assert!(!xobject_passes("R-6.2.8-5", mask(Some(8))));
    assert_eq!(
        on_xobjects(
            "R-6.2.8-5",
            vec![image(ImageRole::XObject)],
            Completeness::Complete
        ),
        RuleOutcome::NotApplicable
    );
}

#[test]
fn form_xobjects() {
    let with = |entries: FormEntries| XObjectFact {
        form: Some(entries),
        ..form()
    };
    assert!(xobject_passes("R-6.2.9-1", form()));
    assert!(!xobject_passes(
        "R-6.2.9-1",
        with(FormEntries {
            subtype2: name("PS"),
            postscript: false,
            reference: false,
        })
    ));
    assert!(!xobject_passes(
        "R-6.2.9-1",
        with(FormEntries {
            subtype2: NameEntry::Absent,
            postscript: true,
            reference: false,
        })
    ));
    assert!(!xobject_passes(
        "R-6.2.9-1",
        XObjectFact {
            opi: true,
            ..form()
        }
    ));
    assert!(xobject_passes("R-6.2.9-2", form()));
    assert!(!xobject_passes(
        "R-6.2.9-2",
        with(FormEntries {
            subtype2: NameEntry::Absent,
            postscript: false,
            reference: true,
        })
    ));
    assert!(xobject_passes("R-6.2.9-3", form()));
    assert!(!xobject_passes(
        "R-6.2.9-3",
        XObjectFact {
            subtype: name("PS"),
            image: None,
            form: None,
            ..form()
        }
    ));
}

#[test]
fn blend_modes() {
    let mode = |m: &str| ExtGStateFact {
        blend_mode: Some(m.as_bytes().to_vec()),
        ..state()
    };
    assert!(state_passes("R-6.2.10-1", mode("Multiply")));
    assert!(!state_passes("R-6.2.10-1", mode("Dissolve")));
    // States without BM make the rule not applicable.
    assert_eq!(
        on_states("R-6.2.10-1", vec![state()], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
}

fn halftone(colorant: Option<&str>, halftone_type: Option<i64>, transfer: bool) -> HalftoneFact {
    HalftoneFact {
        colorant: colorant.map(|c| c.as_bytes().to_vec()),
        halftone_type,
        name: None,
        transfer_function: transfer,
    }
}

fn with_halftones(halftones: Vec<HalftoneFact>) -> ExtGStateFact {
    ExtGStateFact {
        halftones,
        ..state()
    }
}

#[test]
fn halftones() {
    // No halftone: not applicable.
    for id in ["R-6.2.5-4", "R-6.2.5-5", "R-6.2.5-6"] {
        assert_eq!(
            on_states(id, vec![state()], Completeness::Complete),
            RuleOutcome::NotApplicable
        );
    }
    let type5 = vec![
        halftone(None, Some(5), false),
        halftone(Some("Cyan"), Some(1), false),
        halftone(Some("Default"), Some(1), true),
        halftone(Some("Spot"), Some(1), true),
    ];
    for id in ["R-6.2.5-4", "R-6.2.5-5", "R-6.2.5-6"] {
        assert!(state_passes(id, with_halftones(type5.clone())), "{id}");
    }
    assert!(!state_passes(
        "R-6.2.5-4",
        with_halftones(vec![halftone(None, Some(6), false)])
    ));
    assert!(!state_passes(
        "R-6.2.5-4",
        with_halftones(vec![halftone(None, None, false)])
    ));
    let mut named = halftone(None, Some(1), false);
    named.name = Some(b"Round".to_vec());
    assert!(!state_passes("R-6.2.5-5", with_halftones(vec![named])));
    for bad in [
        halftone(None, Some(1), true),
        halftone(Some("Black"), Some(1), true),
        halftone(Some("Spot"), Some(1), false),
    ] {
        assert!(!state_passes("R-6.2.5-6", with_halftones(vec![bad])));
    }
}

#[test]
fn jpeg2000_rules() {
    let good = JpxHeader {
        colour_channels: 3,
        colour_space_specs: 1,
        approximate_specs: 0,
        colr_method: 1,
        colr_enum_cs: Some(16),
        bit_depth: 8,
        bpcc_box: false,
        colr_icc: None,
    };
    let jpx = |header: JpxHeader, has_colour_space: bool| {
        let mut x = image(ImageRole::XObject);
        if let Some(entries) = x.image.as_mut() {
            entries.jpx = Some(JpxData::Read(header));
            entries.has_colour_space = has_colour_space;
        }
        x
    };
    for id in [
        "R-6.2.8.3-1",
        "R-6.2.8.3-2",
        "R-6.2.8.3-3",
        "R-6.2.8.3-4",
        "R-6.2.8.3-5",
    ] {
        assert!(xobject_passes(id, jpx(good, false)), "{id}");
        assert_eq!(
            on_xobjects(id, vec![image(ImageRole::XObject)], Completeness::Complete),
            RuleOutcome::NotApplicable,
            "{id}"
        );
    }
    let fails = |id, header, has_cs| !xobject_passes(id, jpx(header, has_cs));
    assert!(fails(
        "R-6.2.8.3-1",
        JpxHeader {
            colour_channels: 2,
            ..good
        },
        true
    ));
    let specs = JpxHeader {
        colour_space_specs: 2,
        approximate_specs: 0,
        ..good
    };
    assert!(fails("R-6.2.8.3-2", specs, false));
    // ISO 19005-3 §6.2.8.3: an image /ColorSpace does not exempt the data.
    assert!(fails("R-6.2.8.3-2", specs, true));
    let method = JpxHeader {
        colr_method: 4,
        ..good
    };
    assert!(fails("R-6.2.8.3-3", method, false));
    // ISO 19005-3 §6.2.8.3: an image /ColorSpace does not exempt the data.
    assert!(fails("R-6.2.8.3-3", method, true));
    let jab = JpxHeader {
        colr_enum_cs: Some(19),
        ..good
    };
    assert!(fails("R-6.2.8.3-4", jab, false));
    // ISO 19005-3 §6.2.8.3: an image /ColorSpace does not exempt the data.
    assert!(fails("R-6.2.8.3-4", jab, true));
    assert!(fails(
        "R-6.2.8.3-5",
        JpxHeader {
            bpcc_box: true,
            ..good
        },
        true
    ));
    assert!(fails(
        "R-6.2.8.3-5",
        JpxHeader {
            bit_depth: 39,
            ..good
        },
        true
    ));
    assert!(fails(
        "R-6.2.8.3-5",
        JpxHeader {
            bit_depth: 0,
            ..good
        },
        true
    ));
    // ISO 19005-3 §6.2.8.3 supplementary check on an embedded ICC profile.
    let icc = "ISO-19005-3:2012/6.2.8.3/jpx-embedded-icc-header";
    assert!(rule(icc).supplementary());
    assert_eq!(
        on_xobjects(icc, vec![jpx(good, false)], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
    let profile = |class: &[u8; 4], space: &[u8; 4], major| JpxHeader {
        colr_method: 2,
        colr_enum_cs: None,
        colr_icc: Some(Ok(IccHeader {
            version: [major, 0, 0, 0],
            device_class: *class,
            colour_space: *space,
            connection_space: *b"XYZ ",
        })),
        ..good
    };
    assert!(xobject_passes(
        icc,
        jpx(profile(b"mntr", b"RGB ", 4), false)
    ));
    assert!(fails(icc, profile(b"link", b"RGB ", 4), false));
    assert!(fails(icc, profile(b"mntr", b"HSV ", 4), false));
    // No version cut-off.
    assert!(xobject_passes(
        icc,
        jpx(profile(b"prtr", b"CMYK", 5), false)
    ));
    let cut = JpxHeader {
        colr_icc: Some(Err("the profile is cut short")),
        ..good
    };
    assert!(fails(icc, cut, false));
    // Unread data leaves the rules undecided.
    let mut unread = image(ImageRole::XObject);
    if let Some(entries) = unread.image.as_mut() {
        entries.jpx = Some(JpxData::Unread);
    }
    assert!(matches!(
        on_xobjects("R-6.2.8.3-1", vec![unread], Completeness::Complete),
        RuleOutcome::Indeterminate(_)
    ));
}
