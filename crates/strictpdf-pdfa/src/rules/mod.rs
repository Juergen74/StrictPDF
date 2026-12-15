//! Rule implementations, grouped by ISO 19005-3 clause.

/// A rule whose whole implementation is its `evaluate` body.
macro_rules! rule {
    (
        $(#[$doc:meta])*
        $name:ident, $id:literal, $clause:literal, $description:literal,
        $request:expr, |$evidence:ident| $body:expr
    ) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub(crate) struct $name;

        impl crate::Rule for $name {
            fn id(&self) -> crate::RuleId {
                crate::RuleId($id)
            }

            fn clause(&self) -> crate::Clause {
                crate::Clause($clause)
            }

            fn description(&self) -> &'static str {
                $description
            }

            fn requires(&self) -> strictpdf_verification::EvidenceRequest {
                $request
            }

            fn evaluate(
                &self,
                $evidence: &strictpdf_verification::EvidenceSet,
            ) -> crate::RuleOutcome {
                $body
            }
        }
    };
}

/// A supplementary check (an `ISO-…` id, [`Rule::supplementary`]) whose
/// whole implementation is its `evaluate` body.
///
/// [`Rule::supplementary`]: crate::Rule::supplementary
macro_rules! supplementary {
    (
        $(#[$doc:meta])*
        $name:ident, $id:literal, $clause:literal, $description:literal,
        $request:expr, |$evidence:ident| $body:expr
    ) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub(crate) struct $name;

        impl crate::Rule for $name {
            fn id(&self) -> crate::RuleId {
                crate::RuleId($id)
            }

            fn clause(&self) -> crate::Clause {
                crate::Clause($clause)
            }

            fn description(&self) -> &'static str {
                $description
            }

            fn requires(&self) -> strictpdf_verification::EvidenceRequest {
                $request
            }

            fn supplementary(&self) -> bool {
                true
            }

            fn evaluate(
                &self,
                $evidence: &strictpdf_verification::EvidenceSet,
            ) -> crate::RuleOutcome {
                $body
            }
        }
    };
}

pub(crate) mod actions;
pub(crate) mod annotations;
pub(crate) mod colour;
pub(crate) mod content;
pub(crate) mod features;
pub(crate) mod file_structure;
pub(crate) mod files;
pub(crate) mod fonts;
pub(crate) mod forms;
pub(crate) mod graphics;
pub(crate) mod metadata;
pub(crate) mod objects;
pub(crate) mod optional_content;
pub(crate) mod signatures;
pub(crate) mod streams;
pub(crate) mod supplementary;
pub(crate) mod syntax;
pub(crate) mod xmp_predefined;
pub(crate) mod xmp_properties;
pub(crate) mod xmp_schemas;
pub(crate) mod xmp_types;

use strictpdf_core::{Completeness, IncompleteReason};
use strictpdf_verification::{EvidenceSet, Facts, StructuralDefect};

use crate::{RuleOutcome, Violation};

/// Checks every observation of a fact family.
///
/// - Any observation `check` objects to: `Failed`, even when the family is
///   incomplete (a confirmed violation survives, DESIGN_RATIONALE §1.4);
/// - otherwise an incomplete family: `Indeterminate`;
/// - otherwise no observation at all: `NotApplicable` (the subject does
///   not occur);
/// - otherwise `Passed`.
pub(crate) fn each<T>(
    facts: Option<&Facts<T>>,
    check: impl Fn(&T) -> Option<String>,
) -> RuleOutcome {
    let Some(facts) = facts else {
        return RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
            feature: "evidence was not collected",
        });
    };
    let violations: Vec<Violation> = facts
        .observations
        .iter()
        .filter_map(|o| check(&o.fact).map(|message| Violation::new(message, o.provenance)))
        .collect();
    if !violations.is_empty() {
        return RuleOutcome::Failed(violations);
    }
    match &facts.completeness {
        Completeness::Complete if facts.observations.is_empty() => RuleOutcome::NotApplicable,
        Completeness::Complete => RuleOutcome::Passed,
        Completeness::Incomplete(reason) => RuleOutcome::Indeterminate(reason.clone()),
        _ => RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
            feature: "unknown completeness",
        }),
    }
}

/// Like [`each`], for families that always have exactly one observation
/// when complete: an empty complete family is `Indeterminate`, not
/// `NotApplicable`.
pub(crate) fn single<T>(
    facts: Option<&Facts<T>>,
    check: impl Fn(&T) -> Option<String>,
) -> RuleOutcome {
    match each(facts, check) {
        RuleOutcome::NotApplicable => RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
            feature: "no observation for a single-fact rule",
        }),
        outcome => outcome,
    }
}

/// The facts of a kind, or the outcome to return when they are missing or
/// incomplete. A requested fact family is always present; `None` would be
/// an engine bug and is reported as Indeterminate rather than a panic.
pub(crate) fn complete<T>(facts: Option<&Facts<T>>) -> Result<&Facts<T>, RuleOutcome> {
    let Some(facts) = facts else {
        return Err(RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
            feature: "evidence was not collected",
        }));
    };
    match &facts.completeness {
        strictpdf_core::Completeness::Complete => Ok(facts),
        strictpdf_core::Completeness::Incomplete(reason) => {
            Err(RuleOutcome::Indeterminate(reason.clone()))
        }
        _ => Err(RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
            feature: "unknown completeness",
        })),
    }
}

/// `outcome`, except that a satisfied outcome becomes `NotApplicable`
/// when the facts are complete and no observation is a `subject` of the
/// rule.
pub(crate) fn only_if<T>(
    facts: Option<&Facts<T>>,
    subject: impl Fn(&T) -> bool,
    outcome: RuleOutcome,
) -> RuleOutcome {
    let Some(facts) = facts else {
        return outcome;
    };
    if outcome.is_satisfied()
        && facts.completeness.is_complete()
        && !facts.observations.iter().any(|o| subject(&o.fact))
    {
        return RuleOutcome::NotApplicable;
    }
    outcome
}

/// One outcome for a rule over several fact families: the violations of
/// all failed outcomes, else the first `Indeterminate`, else `Passed` when
/// any family had a subject, else `NotApplicable`.
pub(crate) fn all_of(outcomes: impl IntoIterator<Item = RuleOutcome>) -> RuleOutcome {
    let mut violations = Vec::new();
    let mut undecided = None;
    let mut passed = false;
    for outcome in outcomes {
        match outcome {
            RuleOutcome::Failed(found) => violations.extend(found),
            RuleOutcome::Passed => passed = true,
            RuleOutcome::NotApplicable => {}
            other => {
                undecided.get_or_insert(other);
            }
        }
    }
    if !violations.is_empty() {
        RuleOutcome::Failed(violations)
    } else if let Some(outcome) = undecided {
        outcome
    } else if passed {
        RuleOutcome::Passed
    } else {
        RuleOutcome::NotApplicable
    }
}

/// `Failed` when the parse stopped at one of `defects`: the file has no
/// inventory to show the defect in, so the parser's problem is the
/// evidence. `NotApplicable` otherwise; combine it with the rule's own
/// facts in [`all_of`].
pub(crate) fn stopped_at(evidence: &EvidenceSet, defects: &[StructuralDefect]) -> RuleOutcome {
    each(evidence.parse_stop.as_ref(), |fact| {
        defects
            .contains(&fact.defect)
            .then(|| format!("the file could not be read past it: {}", fact.detail))
    })
}

/// `NotApplicable` read as `Passed`, for rules whose subject always exists
/// (the document, its pages) even when no fact family observation does.
pub(crate) fn always_applies(outcome: RuleOutcome) -> RuleOutcome {
    match outcome {
        RuleOutcome::NotApplicable => RuleOutcome::Passed,
        outcome => outcome,
    }
}
