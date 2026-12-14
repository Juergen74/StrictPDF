//! Evaluating a profile and aggregating the outcomes.

use strictpdf_core::{Completeness, WorkBudget};
use strictpdf_verification::{EvidenceRequest, Verifier};

use crate::{Clause, Profile, RuleId, RuleOutcome};

/// The overall conformance decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConformanceStatus {
    Compliant,
    NonCompliant,
    Indeterminate,
}

/// The outcome of one rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleResult {
    pub id: RuleId,
    pub clause: Clause,
    pub description: &'static str,
    /// A check outside the normative profile.
    pub supplementary: bool,
    pub outcome: RuleOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConformanceReport {
    pub profile: &'static str,
    pub status: ConformanceStatus,
    /// In profile order.
    pub results: Vec<RuleResult>,
    /// Rules in the normative profile, implemented or not.
    pub total_rules: usize,
}

/// The status rule carried over unchanged from 0.8 (`validator.rs::status`):
/// a confirmed violation is never lost; compliance needs complete parsing
/// and every rule of the profile decided in the file's favour.
pub fn status(
    parsing: &Completeness,
    confirmed_violation: bool,
    rules_complete: bool,
) -> ConformanceStatus {
    if confirmed_violation {
        ConformanceStatus::NonCompliant
    } else if parsing.is_complete() && rules_complete {
        ConformanceStatus::Compliant
    } else {
        ConformanceStatus::Indeterminate
    }
}

/// Collects the evidence every rule of `profile` needs, once, and evaluates
/// the rules. `parsing` says whether the physical parse accounted for the
/// whole file.
pub fn evaluate(
    profile: &Profile,
    verifier: &mut Verifier<'_, '_>,
    parsing: &Completeness,
    budget: &mut WorkBudget,
) -> ConformanceReport {
    let request = profile
        .rules()
        .iter()
        .fold(EvidenceRequest::none(), |request, rule| {
            request.union(rule.requires())
        });
    let evidence = verifier.collect(&request, budget);
    let results: Vec<RuleResult> = profile
        .rules()
        .iter()
        .map(|rule| RuleResult {
            id: rule.id(),
            clause: rule.clause(),
            description: rule.description(),
            supplementary: rule.supplementary(),
            outcome: rule.evaluate(&evidence),
        })
        .collect();
    let violation = results.iter().any(|r| r.outcome.is_failed());
    let rules_complete = profile.is_complete() && results.iter().all(|r| r.outcome.is_satisfied());
    ConformanceReport {
        profile: profile.name,
        status: status(parsing, violation, rules_complete),
        results,
        total_rules: profile.total_rules,
    }
}
