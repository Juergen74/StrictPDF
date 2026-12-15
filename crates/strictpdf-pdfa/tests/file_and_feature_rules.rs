//! Rules over file specification, optional content and Catalog feature
//! facts (§6.8 to §6.11), on hand-made evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    CatalogFeaturesFact, ConfigPosition, EmbeddedFileFact, EmbeddedFileParams, EvidenceSet, Facts,
    FileSpecFact, NameEntry, Observation, OptionalContentConfigFact, PresentationStepsFact,
};

fn rule(id: &str) -> &'static dyn Rule {
    *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap()
}

fn many<T>(facts: Vec<T>) -> Facts<T> {
    Facts {
        observations: facts
            .into_iter()
            .map(|fact| Observation {
                fact,
                provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
            })
            .collect(),
        completeness: Completeness::Complete,
    }
}

fn name(n: &str) -> NameEntry {
    NameEntry::Name(n.as_bytes().to_vec())
}

fn good_spec() -> FileSpecFact {
    FileSpecFact {
        object: Some(ObjRef {
            num: 4,
            generation: 0,
        }),
        in_embedded_files: true,
        has_embedded_file: true,
        has_file_name: true,
        has_unicode_file_name: true,
        relationship: name("Source"),
        associated: true,
    }
}

fn on_specs(id: &str, specs: Vec<FileSpecFact>) -> RuleOutcome {
    let mut set = EvidenceSet::default();
    set.file_specifications = Some(many(specs));
    rule(id).evaluate(&set)
}

#[test]
fn file_specification_rules() {
    for id in ["R-6.8-2", "R-6.8-3", "R-6.8-4"] {
        assert_eq!(on_specs(id, vec![]), RuleOutcome::NotApplicable, "{id}");
        assert_eq!(on_specs(id, vec![good_spec()]), RuleOutcome::Passed, "{id}");
    }
    let no_uf = FileSpecFact {
        has_unicode_file_name: false,
        ..good_spec()
    };
    assert!(on_specs("R-6.8-2", vec![no_uf.clone()]).is_failed());
    let not_embedded = FileSpecFact {
        has_embedded_file: false,
        ..no_uf
    };
    assert_eq!(on_specs("R-6.8-2", vec![not_embedded]), RuleOutcome::Passed);
    for relationship in [NameEntry::Absent, NameEntry::Malformed] {
        let spec = FileSpecFact {
            relationship,
            ..good_spec()
        };
        assert!(on_specs("R-6.8-3", vec![spec]).is_failed());
    }
    let unassociated = FileSpecFact {
        associated: false,
        ..good_spec()
    };
    assert!(on_specs("R-6.8-4", vec![unassociated]).is_failed());
}

#[test]
fn embedded_file_subtype_rule() {
    let eval = |subtype| {
        let mut set = EvidenceSet::default();
        set.embedded_files = Some(many(vec![EmbeddedFileFact {
            stream: ObjRef {
                num: 7,
                generation: 0,
            },
            subtype,
            params: EmbeddedFileParams::ModDate,
        }]));
        rule("R-6.8-1").evaluate(&set)
    };
    assert_eq!(eval(name("application/xml")), RuleOutcome::Passed);
    assert!(eval(name("xml")).is_failed());
    assert!(eval(NameEntry::Absent).is_failed());
    let mut set = EvidenceSet::default();
    set.embedded_files = Some(many(vec![]));
    assert_eq!(rule("R-6.8-1").evaluate(&set), RuleOutcome::NotApplicable);
}

fn config(name: Option<&str>) -> OptionalContentConfigFact {
    OptionalContentConfigFact {
        position: ConfigPosition::Default,
        name: name.map(|n| n.as_bytes().to_vec()),
        duplicate_name: false,
        groups_not_in_order: vec![],
        has_auto_state: false,
    }
}

#[test]
fn optional_content_rules() {
    let eval = |id: &str, configs: Vec<OptionalContentConfigFact>| {
        let mut set = EvidenceSet::default();
        set.optional_content_configs = Some(many(configs));
        rule(id).evaluate(&set)
    };
    for id in ["R-6.9-1", "R-6.9-2", "R-6.9-3", "R-6.9-4"] {
        assert_eq!(eval(id, vec![]), RuleOutcome::NotApplicable, "{id}");
        assert_eq!(
            eval(id, vec![config(Some("a"))]),
            RuleOutcome::Passed,
            "{id}"
        );
    }
    assert!(eval("R-6.9-1", vec![config(None)]).is_failed());
    assert!(eval("R-6.9-1", vec![config(Some(""))]).is_failed());
    let duplicate = OptionalContentConfigFact {
        duplicate_name: true,
        ..config(Some("a"))
    };
    assert!(eval("R-6.9-2", vec![duplicate]).is_failed());
    let unordered = OptionalContentConfigFact {
        groups_not_in_order: vec![b"x".to_vec()],
        ..config(Some("a"))
    };
    assert!(eval("R-6.9-3", vec![unordered]).is_failed());
    let auto = OptionalContentConfigFact {
        has_auto_state: true,
        ..config(Some("a"))
    };
    assert!(eval("R-6.9-4", vec![auto]).is_failed());
}

#[test]
fn catalog_feature_rules() {
    let eval = |id: &str, alternate_presentations, requirements| {
        let mut set = EvidenceSet::default();
        set.catalog_features = Some(many(vec![CatalogFeaturesFact {
            alternate_presentations,
            requirements,
        }]));
        rule(id).evaluate(&set)
    };
    assert_eq!(eval("R-6.10-1", false, true), RuleOutcome::Passed);
    assert!(eval("R-6.10-1", true, false).is_failed());
    assert_eq!(eval("R-6.11-1", true, false), RuleOutcome::Passed);
    assert!(eval("R-6.11-1", false, true).is_failed());

    let steps = |pages: Vec<usize>| {
        let mut set = EvidenceSet::default();
        set.presentation_steps = Some(many(
            pages
                .into_iter()
                .map(|page| PresentationStepsFact { page })
                .collect(),
        ));
        rule("R-6.10-2").evaluate(&set)
    };
    assert_eq!(steps(vec![]), RuleOutcome::Passed);
    assert!(steps(vec![2]).is_failed());
}
