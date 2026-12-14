//! The rule interface.

use std::fmt;

use strictpdf_core::{IncompleteReason, Provenance};
use strictpdf_verification::{EvidenceRequest, EvidenceSet};

/// A rule id of the pinned profile, e.g. `R-6.1.2-1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuleId(pub &'static str);

/// An ISO 19005-3 clause, e.g. `6.1.2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Clause(pub &'static str);

impl fmt::Display for RuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl fmt::Display for Clause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// One confirmed violation and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub message: String,
    pub provenance: Provenance,
}

impl Violation {
    pub fn new(message: impl Into<String>, provenance: Provenance) -> Self {
        Self {
            message: message.into(),
            provenance,
        }
    }
}

/// What a rule decided.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RuleOutcome {
    Passed,
    /// At least one confirmed violation.
    Failed(Vec<Violation>),
    /// The evidence needed to decide is incomplete.
    Indeterminate(IncompleteReason),
    /// The rule's subject does not occur in the file.
    NotApplicable,
    /// StrictPDF does not implement this rule yet.
    Unsupported,
}

impl RuleOutcome {
    pub fn is_failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }

    /// Passed or not applicable: nothing more to know.
    pub fn is_satisfied(&self) -> bool {
        matches!(self, Self::Passed | Self::NotApplicable)
    }
}

/// A conformance rule.
pub trait Rule: Sync {
    fn id(&self) -> RuleId;
    fn clause(&self) -> Clause;
    /// One sentence saying what the rule requires.
    fn description(&self) -> &'static str;
    /// The facts the rule needs. Only these are collected.
    fn requires(&self) -> EvidenceRequest;
    /// True for checks outside the normative profile (ids starting with
    /// `ISO-`). They are evaluated, but do not count towards
    /// [`Profile::total_rules`](crate::Profile).
    fn supplementary(&self) -> bool {
        false
    }
    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome;
}
