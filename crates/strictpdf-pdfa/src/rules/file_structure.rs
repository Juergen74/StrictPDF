//! ISO 19005-3 §6.1: file structure.

use strictpdf_verification::{
    EncryptionFact, EvidenceRequest, EvidenceSet, FactKind, FileId, HeaderCommentFact, HeaderFact,
    Observation, StructuralDefect,
};

use super::{all_of, complete, each, single, stopped_at};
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

/// R-6.1.2-2: the header line is followed by a comment of at least four
/// bytes above 127.
#[derive(Debug)]
pub(crate) struct BinaryComment;

impl Rule for BinaryComment {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.2-2")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.2")
    }

    fn description(&self) -> &'static str {
        "The header line is followed by a comment line whose first four bytes after % are above 127."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::HeaderComment)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        single(evidence.header_comment.as_ref(), |fact| match fact {
            HeaderCommentFact::Comment { bytes } if bytes.iter().all(|b| *b > 127) => None,
            HeaderCommentFact::Comment { bytes } => Some(format!(
                "the comment after the header starts with {bytes:02X?}, not four bytes above 127"
            )),
            HeaderCommentFact::NoComment => {
                Some("the line after the header is not a comment".to_string())
            }
            _ => Some("the line after the header could not be classified".to_string()),
        })
    }
}

/// R-6.1.3-2: the trailer does not declare encryption.
#[derive(Debug)]
pub(crate) struct NotEncrypted;

impl Rule for NotEncrypted {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.3-2")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.3")
    }

    fn description(&self) -> &'static str {
        "The file trailer does not contain an Encrypt entry."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::Encryption)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        single(evidence.encryption.as_ref(), |fact| match fact {
            EncryptionFact::NotDeclared => None,
            EncryptionFact::Declared { revision } => Some(format!(
                "the trailer has an Encrypt entry (from revision {})",
                revision.0
            )),
            _ => Some("the trailer's Encrypt entry could not be classified".to_string()),
        })
    }
}

/// R-6.1.3-3: nothing but one optional EOL marker follows the last `%%EOF`.
#[derive(Debug)]
pub(crate) struct NothingAfterEof;

impl Rule for NothingAfterEof {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.3-3")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.3")
    }

    fn description(&self) -> &'static str {
        "No data follows the last end-of-file marker except a single optional end-of-line marker."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::FileEnd)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        single(evidence.file_end.as_ref(), |fact| {
            let extra = fact.extra_bytes();
            (extra > 0).then(|| format!("{extra} bytes follow the last %%EOF marker"))
        })
    }
}

/// R-6.1.4-2: in every classic cross-reference table the `xref` keyword is
/// followed by exactly one EOL marker. Not applicable to files that use
/// cross-reference streams only.
#[derive(Debug)]
pub(crate) struct XrefKeywordEol;

impl Rule for XrefKeywordEol {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.4-2")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.4")
    }

    fn description(&self) -> &'static str {
        "The xref keyword and the cross-reference subsection header are separated by a single EOL marker."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::XrefKeywords).with(FactKind::ParseStop)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        all_of([
            each(evidence.xref_keywords.as_ref(), |fact| {
                (!fact.is_single_eol()).then(|| {
                    format!(
                        "the xref keyword of revision {} is followed by {} bytes that are not one EOL marker",
                        fact.revision.0,
                        fact.separator.len()
                    )
                })
            }),
            stopped_at(evidence, &[StructuralDefect::XrefKeywordEol]),
        ])
    }
}
