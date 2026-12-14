//! Rule implementations, grouped by ISO 19005-3 clause.

pub(crate) mod file_structure;
pub(crate) mod metadata;

use strictpdf_core::IncompleteReason;
use strictpdf_verification::Facts;

use crate::RuleOutcome;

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
