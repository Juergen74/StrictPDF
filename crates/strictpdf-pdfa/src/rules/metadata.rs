//! ISO 19005-3 §6.6: metadata.

use strictpdf_core::IncompleteReason;
use strictpdf_verification::{CatalogMetadataFact, EvidenceRequest, EvidenceSet, FactKind};

use super::complete;
use super::file_structure::outcome;
use crate::{Clause, Rule, RuleId, RuleOutcome, Violation};

/// R-6.6.2.1-1: the Catalog has a `/Metadata` stream.
#[derive(Debug)]
pub(crate) struct CatalogMetadataPresent;

impl Rule for CatalogMetadataPresent {
    fn id(&self) -> RuleId {
        RuleId("R-6.6.2.1-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.6.2.1")
    }

    fn description(&self) -> &'static str {
        "The document Catalog has a Metadata entry that is a stream."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::CatalogMetadata)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let facts = match complete(evidence.catalog_metadata.as_ref()) {
            Ok(facts) => facts,
            Err(outcome) => return outcome,
        };
        let mut violations = Vec::new();
        for observation in &facts.observations {
            let message = match &observation.fact {
                CatalogMetadataFact::Stream { .. } => continue,
                // Two values and no rule for choosing one: not a confirmed
                // absence.
                CatalogMetadataFact::Duplicate => {
                    return RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
                        feature: "duplicate Catalog Metadata key",
                    });
                }
                CatalogMetadataFact::Absent => "the Catalog has no Metadata entry",
                CatalogMetadataFact::Null(_) => {
                    "the Catalog's Metadata entry is null or refers to no object"
                }
                CatalogMetadataFact::NotAStream { .. } => {
                    "the Catalog's Metadata entry is not a stream"
                }
                _ => "the Catalog's Metadata entry could not be classified",
            };
            violations.push(Violation::new(message, observation.provenance));
        }
        outcome(violations, facts.observations.is_empty())
    }
}
