//! Rules over annotation, form and action facts (§6.3, §6.4, §6.5), on
//! hand-made evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    AcroFormEntries, ActionFact, ActionSource, AdditionalActionsFact, AdditionalActionsHolder,
    AnnotationFact, AnnotationFlags, Appearance, EvidenceSet, Facts, FormFieldFact,
    InteractiveFormFact, NameEntry, NormalAppearance, Observation,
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

fn normal(normal: NormalAppearance) -> Appearance {
    Appearance::Dictionary {
        keys: vec![b"N".to_vec()],
        normal,
    }
}

/// A Text annotation that satisfies every §6.3 rule.
fn good() -> AnnotationFact {
    AnnotationFact {
        page: 0,
        object: Some(ObjRef {
            num: 4,
            generation: 0,
        }),
        subtype: name("Text"),
        flags: AnnotationFlags::Value(4),
        zero_size: Some(false),
        appearance: normal(NormalAppearance::Stream),
        field_type: NameEntry::Absent,
        has_action: false,
        has_additional_actions: false,
    }
}

fn on_annotations(id: &str, facts: Vec<AnnotationFact>, completeness: Completeness) -> RuleOutcome {
    let mut set = EvidenceSet::default();
    set.annotations = Some(many(facts, completeness));
    rule(id).evaluate(&set)
}

fn passes(id: &str, a: AnnotationFact) -> bool {
    match on_annotations(id, vec![a], Completeness::Complete) {
        RuleOutcome::Passed => true,
        RuleOutcome::Failed(_) => false,
        other => panic!("{id}: {other:?}"),
    }
}

const ANNOTATION_RULES: [&str; 8] = [
    "R-6.3.1-1",
    "R-6.3.2-1",
    "R-6.3.2-2",
    "R-6.3.3-1",
    "R-6.3.3-2",
    "R-6.3.3-3",
    "R-6.3.3-4",
    "R-6.4.1-1",
];

#[test]
fn annotation_rules_need_annotations() {
    for id in ANNOTATION_RULES {
        assert_eq!(
            on_annotations(id, vec![], Completeness::Complete),
            RuleOutcome::NotApplicable,
            "{id}"
        );
        assert!(
            matches!(
                on_annotations(id, vec![], incomplete()),
                RuleOutcome::Indeterminate(_)
            ),
            "{id}"
        );
    }
    for id in &ANNOTATION_RULES[..7] {
        assert!(passes(id, good()), "{id}");
    }
    // R-6.4.1-1 is about widgets only.
    assert_eq!(
        on_annotations("R-6.4.1-1", vec![good()], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
}

#[test]
fn subtype_rule() {
    for (subtype, ok) in [
        (name("Widget"), true),
        (name("Redact"), true),
        (name("3D"), false),
        (name("Movie"), false),
        (NameEntry::Absent, false),
        (NameEntry::Malformed, false),
    ] {
        let a = AnnotationFact { subtype, ..good() };
        assert_eq!(passes("R-6.3.1-1", a), ok);
    }
}

#[test]
fn flag_rules() {
    for (flags, subtype, present, values) in [
        (AnnotationFlags::Absent, "Text", false, true),
        (AnnotationFlags::Absent, "Popup", true, true),
        (AnnotationFlags::Malformed, "Text", false, true),
        (AnnotationFlags::Value(4), "Text", true, true),
        (AnnotationFlags::Value(4 | 1024), "Text", true, true),
        (AnnotationFlags::Value(0), "Text", true, false),
        (AnnotationFlags::Value(4 | 2), "Text", true, false),
        (AnnotationFlags::Value(4 | 32), "Text", true, false),
        (AnnotationFlags::Value(4 | 256), "Text", true, false),
    ] {
        let a = AnnotationFact {
            flags,
            subtype: name(subtype),
            ..good()
        };
        assert_eq!(passes("R-6.3.2-1", a.clone()), present, "{flags:?}");
        assert_eq!(passes("R-6.3.2-2", a), values, "{flags:?}");
    }
}

#[test]
fn appearance_presence_rule() {
    let none = AnnotationFact {
        appearance: Appearance::Absent,
        ..good()
    };
    assert!(!passes("R-6.3.3-1", none.clone()));
    assert!(!passes(
        "R-6.3.3-1",
        AnnotationFact {
            appearance: Appearance::NotDictionary,
            ..good()
        }
    ));
    assert!(!passes(
        "R-6.3.3-1",
        AnnotationFact {
            zero_size: None,
            ..none.clone()
        }
    ));
    assert!(passes(
        "R-6.3.3-1",
        AnnotationFact {
            zero_size: Some(true),
            ..none.clone()
        }
    ));
    for exempt in ["Popup", "Link"] {
        assert!(passes(
            "R-6.3.3-1",
            AnnotationFact {
                subtype: name(exempt),
                ..none.clone()
            }
        ));
    }
}

#[test]
fn appearance_key_and_type_rules() {
    let extra = AnnotationFact {
        appearance: Appearance::Dictionary {
            keys: vec![b"N".to_vec(), b"D".to_vec()],
            normal: NormalAppearance::Other,
        },
        ..good()
    };
    assert!(!passes("R-6.3.3-2", extra.clone()));
    // Not "AP == N": the other two rules do not apply.
    assert!(passes("R-6.3.3-3", extra.clone()));
    assert!(passes("R-6.3.3-4", extra));

    let button = |n| AnnotationFact {
        subtype: name("Widget"),
        field_type: name("Btn"),
        appearance: normal(n),
        ..good()
    };
    let other = |n| AnnotationFact {
        appearance: normal(n),
        ..good()
    };
    for (n, button_ok, other_ok) in [
        (NormalAppearance::Stream, false, true),
        (NormalAppearance::States { streams: 2 }, true, false),
        (NormalAppearance::States { streams: 0 }, false, false),
        (NormalAppearance::Missing, false, false),
        (NormalAppearance::Other, false, false),
    ] {
        assert_eq!(passes("R-6.3.3-3", button(n.clone())), button_ok, "{n:?}");
        assert!(passes("R-6.3.3-4", button(n.clone())), "{n:?}");
        assert!(passes("R-6.3.3-3", other(n.clone())), "{n:?}");
        assert_eq!(passes("R-6.3.3-4", other(n.clone())), other_ok, "{n:?}");
    }
    // A text-field widget needs a stream.
    let text_field = AnnotationFact {
        subtype: name("Widget"),
        field_type: name("Tx"),
        appearance: normal(NormalAppearance::States { streams: 1 }),
        ..good()
    };
    assert!(!passes("R-6.3.3-4", text_field));
}

#[test]
fn widget_action_rule() {
    let widget = |a, aa| AnnotationFact {
        subtype: name("Widget"),
        has_action: a,
        has_additional_actions: aa,
        ..good()
    };
    assert!(passes("R-6.4.1-1", widget(false, false)));
    assert!(!passes("R-6.4.1-1", widget(true, false)));
    assert!(!passes("R-6.4.1-1", widget(false, true)));
}

#[test]
fn form_rules() {
    let fields = |a: bool, aa: bool| {
        let mut set = EvidenceSet::default();
        set.form_fields = Some(many(
            vec![FormFieldFact {
                object: None,
                has_action: a,
                has_additional_actions: aa,
            }],
            Completeness::Complete,
        ));
        rule("R-6.4.1-2").evaluate(&set)
    };
    assert_eq!(fields(false, false), RuleOutcome::Passed);
    assert!(fields(false, true).is_failed());
    // ISO 19005-3 §6.4.1 forbids /A in a field dictionary too.
    assert!(fields(true, false).is_failed());

    let form = |id: &str, acro_form: Option<AcroFormEntries>, needs_rendering: bool| {
        let mut set = EvidenceSet::default();
        set.interactive_form = Some(many(
            vec![InteractiveFormFact {
                acro_form,
                needs_rendering,
            }],
            Completeness::Complete,
        ));
        rule(id).evaluate(&set)
    };
    let entries = |need_appearances, xfa| {
        Some(AcroFormEntries {
            need_appearances,
            xfa,
        })
    };
    assert_eq!(form("R-6.4.1-3", None, false), RuleOutcome::NotApplicable);
    assert_eq!(form("R-6.4.2-1", None, false), RuleOutcome::NotApplicable);
    assert_eq!(
        form("R-6.4.1-3", entries(false, true), false),
        RuleOutcome::Passed
    );
    assert!(form("R-6.4.1-3", entries(true, false), false).is_failed());
    assert_eq!(
        form("R-6.4.2-1", entries(true, false), false),
        RuleOutcome::Passed
    );
    assert!(form("R-6.4.2-1", entries(false, true), false).is_failed());
    assert_eq!(form("R-6.4.2-2", None, false), RuleOutcome::Passed);
    assert!(form("R-6.4.2-2", None, true).is_failed());
}

fn action(subtype: NameEntry, named: Option<NameEntry>) -> ActionFact {
    ActionFact {
        object: None,
        source: ActionSource::OpenAction,
        subtype,
        named,
    }
}

#[test]
fn action_rules() {
    let eval = |id: &str, facts: Vec<ActionFact>| {
        let mut set = EvidenceSet::default();
        set.actions = Some(many(facts, Completeness::Complete));
        rule(id).evaluate(&set)
    };
    assert_eq!(eval("R-6.5.1-1", vec![]), RuleOutcome::NotApplicable);
    assert_eq!(eval("R-6.5.1-2", vec![]), RuleOutcome::NotApplicable);
    let uri = action(name("URI"), None);
    assert_eq!(eval("R-6.5.1-1", vec![uri.clone()]), RuleOutcome::Passed);
    assert_eq!(
        eval("R-6.5.1-2", vec![uri.clone()]),
        RuleOutcome::NotApplicable
    );
    for bad in [name("JavaScript"), name("Launch"), NameEntry::Absent] {
        assert!(eval("R-6.5.1-1", vec![uri.clone(), action(bad, None)]).is_failed());
    }
    let named = |n: &str| action(name("Named"), Some(name(n)));
    assert_eq!(
        eval("R-6.5.1-2", vec![named("NextPage")]),
        RuleOutcome::Passed
    );
    assert!(eval("R-6.5.1-2", vec![named("Print")]).is_failed());
    assert!(
        eval(
            "R-6.5.1-2",
            vec![action(name("Named"), Some(NameEntry::Absent))]
        )
        .is_failed()
    );
}

#[test]
fn additional_action_rules() {
    let eval = |id: &str, holders: Vec<AdditionalActionsHolder>| {
        let mut set = EvidenceSet::default();
        set.additional_actions = Some(many(
            holders
                .into_iter()
                .map(|holder| AdditionalActionsFact { holder })
                .collect(),
            Completeness::Complete,
        ));
        rule(id).evaluate(&set)
    };
    let page = AdditionalActionsHolder::Page { index: 0 };
    let catalog = AdditionalActionsHolder::Catalog;
    // The Catalog and pages always exist: no holder means Passed.
    assert_eq!(eval("R-6.5.2-1", vec![]), RuleOutcome::Passed);
    assert_eq!(eval("R-6.5.2-2", vec![]), RuleOutcome::Passed);
    assert_eq!(eval("R-6.5.2-1", vec![page]), RuleOutcome::Passed);
    assert!(eval("R-6.5.2-1", vec![catalog]).is_failed());
    assert_eq!(eval("R-6.5.2-2", vec![catalog]), RuleOutcome::Passed);
    assert!(eval("R-6.5.2-2", vec![page]).is_failed());
}
