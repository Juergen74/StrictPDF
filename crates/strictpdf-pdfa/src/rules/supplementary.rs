//! Supplementary checks: requirements of the standards that the pinned
//! veraPDF profile does not test. Their ids name the ISO clause
//! (DESIGN_RATIONALE §3). They never count as profile rules, but a
//! confirmed violation makes the file non-compliant like any other.

use strictpdf_verification::{EvidenceRequest, EvidenceSet, FactKind};

use super::each;
use crate::{Clause, Rule, RuleId, RuleOutcome};

/// ISO 32000-1 §14.4: the first file identifier is permanent and does not
/// change when the file is incrementally updated. ISO 19005-3 §6.1.3 makes
/// the trailer `/ID` mandatory; this checks the base-PDF rule about it.
#[derive(Debug)]
pub(crate) struct PermanentFileIdentifier;

impl Rule for PermanentFileIdentifier {
    fn id(&self) -> RuleId {
        RuleId("ISO-32000-1:2008/14.4/permanent-file-identifier")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.3")
    }

    fn description(&self) -> &'static str {
        "The first file identifier does not change across incremental updates."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::FileIdHistory)
    }

    fn supplementary(&self) -> bool {
        true
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        // No change in a single-revision file is still a pass: the
        // identifier exists and nothing altered it.
        match each(evidence.file_id_history.as_ref(), |change| {
            Some(format!(
                "the first file identifier of revision {} differs from the one of revision {}",
                change.later.0, change.earlier.0
            ))
        }) {
            RuleOutcome::NotApplicable => RuleOutcome::Passed,
            outcome => outcome,
        }
    }
}
