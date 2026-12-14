//! Rules over content facts (§6.1.10, §6.1.13, §6.2.2, §6.2.8), on
//! hand-made evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    ContentContext, ContentStreamFact, EvidenceSet, Facts, InheritedResourceFact, InlineFilters,
    InlineFlag, InlineImageFact, Observation, UndefinedOperatorFact,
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

fn stream(context: ContentContext, max_nesting: usize) -> ContentStreamFact {
    ContentStreamFact {
        context,
        streams: vec![ObjRef {
            num: 4,
            generation: 0,
        }],
        operations: 2 * max_nesting,
        max_nesting,
        open_at_end: 0,
        unmatched_restores: 0,
    }
}

#[test]
fn nesting_rule() {
    let r = rule("R-6.1.13-8");
    let eval = |facts: Vec<ContentStreamFact>, completeness| {
        let mut set = EvidenceSet::default();
        set.content_streams = Some(many(facts, completeness));
        r.evaluate(&set)
    };
    let page = ContentContext::Page { index: 0 };
    assert_eq!(
        eval(vec![stream(page.clone(), 28)], Completeness::Complete),
        RuleOutcome::Passed
    );
    // Content without q is not subject to the rule.
    assert_eq!(
        eval(vec![stream(page.clone(), 0)], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
    assert_eq!(
        eval(vec![], Completeness::Complete),
        RuleOutcome::NotApplicable
    );
    // Per stream (A004): 20 in a page and 20 in a form is fine.
    assert_eq!(
        eval(
            vec![stream(page.clone(), 20), stream(ContentContext::Form, 20)],
            Completeness::Complete
        ),
        RuleOutcome::Passed
    );
    // A violation survives incomplete evidence.
    assert!(eval(vec![stream(ContentContext::Form, 29)], incomplete()).is_failed());
    assert!(matches!(
        eval(vec![stream(page, 3)], incomplete()),
        RuleOutcome::Indeterminate(_)
    ));
}

#[test]
fn undefined_operator_rule() {
    let r = rule("R-6.2.2-1");
    let eval = |facts: Vec<UndefinedOperatorFact>, completeness| {
        let mut set = EvidenceSet::default();
        set.undefined_operators = Some(many(facts, completeness));
        r.evaluate(&set)
    };
    assert_eq!(eval(vec![], Completeness::Complete), RuleOutcome::Passed);
    assert!(matches!(
        eval(vec![], incomplete()),
        RuleOutcome::Indeterminate(_)
    ));
    // BX/EX does not excuse an undefined operator.
    for in_compatibility_section in [false, true] {
        let fact = UndefinedOperatorFact {
            operator: b"UnknownOP".to_vec(),
            in_compatibility_section,
        };
        assert!(eval(vec![fact], incomplete()).is_failed());
    }
}

#[test]
fn explicit_resources_rule() {
    let r = rule("R-6.2.2-2");
    let eval = |facts: Vec<InheritedResourceFact>, completeness| {
        let mut set = EvidenceSet::default();
        set.inherited_resources = Some(many(facts, completeness));
        r.evaluate(&set)
    };
    assert_eq!(eval(vec![], Completeness::Complete), RuleOutcome::Passed);
    assert!(matches!(
        eval(vec![], incomplete()),
        RuleOutcome::Indeterminate(_)
    ));
    for context in [ContentContext::Page { index: 0 }, ContentContext::Form] {
        let fact = InheritedResourceFact {
            context,
            category: b"Font".to_vec(),
            name: b"F1".to_vec(),
        };
        assert!(eval(vec![fact], Completeness::Complete).is_failed());
    }
}

fn image(filters: InlineFilters, interpolate: InlineFlag) -> InlineImageFact {
    InlineImageFact {
        filters,
        interpolate,
    }
}

#[test]
fn inline_filter_rule() {
    let r = rule("R-6.1.10-1");
    let eval = |filters: InlineFilters| {
        let mut set = EvidenceSet::default();
        set.inline_images = Some(many(
            vec![image(filters, InlineFlag::Absent)],
            Completeness::Complete,
        ));
        r.evaluate(&set)
    };
    let names = |names: &[&[u8]]| InlineFilters::Names(names.iter().map(|n| n.to_vec()).collect());
    for ok in [
        &[][..],
        &[&b"AHx"[..], b"Fl"],
        &[b"ASCII85Decode", b"RunLengthDecode"],
        &[b"CCF"],
        &[b"DCT"],
    ] {
        assert_eq!(eval(names(ok)), RuleOutcome::Passed, "{ok:?}");
    }
    for bad in [
        &[&b"LZW"[..]][..],
        &[b"Fl", b"LZWDecode"],
        &[b"Crypt"],
        &[b"JBIG2Decode"],
        &[b"JPXDecode"],
        &[b"Mystery"],
    ] {
        assert!(eval(names(bad)).is_failed(), "{bad:?}");
    }
    assert!(eval(InlineFilters::Malformed).is_failed());

    let mut set = EvidenceSet::default();
    set.inline_images = Some(many(vec![], Completeness::Complete));
    assert_eq!(r.evaluate(&set), RuleOutcome::NotApplicable);
}

#[test]
fn inline_interpolate_is_part_of_the_image_rule() {
    // veraPDF's PDInlineImage is a PDXImage, so R-6.2.8-3 covers `/I`.
    let r = rule("R-6.2.8-3");
    let eval = |interpolate| {
        let mut set = EvidenceSet::default();
        set.xobjects = Some(many(vec![], Completeness::Complete));
        set.inline_images = Some(many(
            vec![image(InlineFilters::Names(vec![]), interpolate)],
            Completeness::Complete,
        ));
        r.evaluate(&set)
    };
    assert_eq!(eval(InlineFlag::Absent), RuleOutcome::Passed);
    assert_eq!(eval(InlineFlag::Value(false)), RuleOutcome::Passed);
    assert!(eval(InlineFlag::Value(true)).is_failed());
    // Not a boolean: false for veraPDF.
    assert_eq!(eval(InlineFlag::Malformed), RuleOutcome::Passed);
}
