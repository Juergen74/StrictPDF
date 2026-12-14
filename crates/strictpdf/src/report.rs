//! Report types.

use strictpdf_core::{ByteSpan, ObjRef};

/// The overall result of validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValidationStatus {
    /// Every rule of the profile was decided in the file's favour.
    Compliant,
    /// At least one confirmed violation.
    NonCompliant,
    /// Neither could be established.
    Indeterminate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Severity {
    Error,
    Warning,
    Information,
}

/// Where a finding is, as far as known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Location {
    pub object: Option<ObjRef>,
    /// Bytes in the file. For an object inside an object stream this is
    /// the whole container; `decoded` then gives the span in its data.
    pub span: Option<ByteSpan>,
    pub decoded: Option<ByteSpan>,
    pub page: Option<usize>,
}

/// One reported problem.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Finding {
    pub rule_id: String,
    pub clause: Option<String>,
    pub description: String,
    pub severity: Severity,
    pub location: Option<Location>,
}

/// A rule's outcome, without details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum RuleOutcomeKind {
    Passed,
    Failed,
    Indeterminate,
    NotApplicable,
    Unsupported,
}

/// One implemented rule and its outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RuleSummary {
    pub rule_id: String,
    pub outcome: RuleOutcomeKind,
    /// Why the rule is indeterminate, when it is.
    pub reason: Option<String>,
}

/// How much of the profile was decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Coverage {
    /// Rules in the normative profile.
    pub total_rules: usize,
    /// Rules StrictPDF evaluates.
    pub implemented: usize,
    pub passed: usize,
    pub failed: usize,
    pub indeterminate: usize,
    pub not_applicable: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ValidationReport {
    pub status: ValidationStatus,
    /// Confirmed violations, in rule order.
    pub findings: Vec<Finding>,
    /// Every implemented rule, in profile order.
    pub rules: Vec<RuleSummary>,
    pub coverage: Coverage,
}

impl ValidationReport {
    /// True only when compliance has been established.
    pub fn is_compliant(&self) -> bool {
        self.status == ValidationStatus::Compliant
    }
}
