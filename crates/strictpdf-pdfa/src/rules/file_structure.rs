//! ISO 19005-3 §6.1: file structure.

use strictpdf_verification::{
    EvidenceRequest, EvidenceSet, FactKind, FileId, HeaderFact, Observation,
};

use super::complete;
use crate::{Clause, Rule, RuleId, RuleOutcome, Violation};

/// R-6.1.2-1: the header starts at byte 0 and declares PDF 1.0 to 1.7.
#[derive(Debug)]
pub(crate) struct HeaderVersion;

impl Rule for HeaderVersion {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.2-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.2")
    }

    fn description(&self) -> &'static str {
        "The file header starts at byte 0 and is %PDF-1.n (n from 0 to 7) on a line of its own."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::FileHeader)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let facts = match complete(evidence.header.as_ref()) {
            Ok(facts) => facts,
            Err(outcome) => return outcome,
        };
        let violations: Vec<Violation> = facts
            .observations
            .iter()
            .filter_map(|Observation { fact, provenance }| {
                let message = match *fact {
                    HeaderFact::Declared {
                        major: 1,
                        minor: 0..=7,
                        line_ends: true,
                    } => return None,
                    HeaderFact::Declared {
                        major: 1,
                        minor: 0..=7,
                        line_ends: false,
                    } => "the header version is not followed by an end-of-line marker".to_string(),
                    HeaderFact::Declared { major, minor, .. } => {
                        format!("the header declares PDF {major}.{minor}, not 1.0 to 1.7")
                    }
                    HeaderFact::NotAtStart => {
                        "the file does not start with a %PDF-x.y header".to_string()
                    }
                    _ => "the header could not be classified".to_string(),
                };
                Some(Violation::new(message, *provenance))
            })
            .collect();
        outcome(violations, facts.observations.is_empty())
    }
}

/// R-6.1.3-1: the file trailer has an `/ID` whose second identifier is a
/// non-empty string.
#[derive(Debug)]
pub(crate) struct FileIdentifier;

impl Rule for FileIdentifier {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.3-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.3")
    }

    fn description(&self) -> &'static str {
        "The file trailer contains an ID entry with two strings, the second one not empty."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::FileIdentifier)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let facts = match complete(evidence.file_id.as_ref()) {
            Ok(facts) => facts,
            Err(outcome) => return outcome,
        };
        let violations: Vec<Violation> = facts
            .observations
            .iter()
            .filter_map(|Observation { fact, provenance }| {
                let message = match &fact.id {
                    FileId::Pair { second, .. } if !second.is_empty() => return None,
                    FileId::Pair { .. } => "the second file identifier is empty".to_string(),
                    FileId::Absent { earlier: None } => {
                        "the file trailer has no ID entry".to_string()
                    }
                    FileId::Absent {
                        earlier: Some(revision),
                    } => format!(
                        "the file trailer has no ID entry (only the trailer of revision {} has one)",
                        revision.0
                    ),
                    FileId::NotAPairOfStrings => {
                        "the trailer ID is not an array of two strings".to_string()
                    }
                    _ => "the trailer ID could not be classified".to_string(),
                };
                Some(Violation::new(message, *provenance))
            })
            .collect();
        outcome(violations, facts.observations.is_empty())
    }
}

/// Failed with the violations, else Passed. A complete fact family with no
/// observation at all cannot happen for these single-fact rules; it is
/// reported as Indeterminate rather than as a pass.
pub(crate) fn outcome(violations: Vec<Violation>, no_observations: bool) -> RuleOutcome {
    if !violations.is_empty() {
        RuleOutcome::Failed(violations)
    } else if no_observations {
        RuleOutcome::Indeterminate(strictpdf_core::IncompleteReason::Unsupported {
            feature: "no observation for a single-fact rule",
        })
    } else {
        RuleOutcome::Passed
    }
}
