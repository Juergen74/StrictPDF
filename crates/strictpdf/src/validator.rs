//! The validation pipeline: parser, document, verification, PDF/A rules.

use strictpdf_core::{
    BudgetKind, ByteSpan, Completeness, IncompleteReason, Limits, Provenance, WorkBudget,
};
use strictpdf_document::{Document, OpenOptions, RevisionPolicy};
use strictpdf_parser::{StructureLimits, SyntaxErrorKind, build_inventory};
use strictpdf_pdfa::{ConformanceStatus, Profile, RuleOutcome, evaluate};
use strictpdf_verification::Verifier;

use crate::report::{
    Coverage, Finding, Location, RuleOutcomeKind, RuleSummary, Severity, ValidationReport,
    ValidationStatus,
};

/// Validates `bytes` against PDF/A-3b with default limits.
pub fn validate_pdfa3b(bytes: &[u8]) -> ValidationReport {
    Validator::pdfa3b().validate(bytes)
}

/// A configured validator.
#[derive(Debug, Clone)]
pub struct Validator {
    profile: &'static Profile,
    limits: Limits,
    structure: StructureLimits,
}

impl Validator {
    pub fn pdfa3b() -> Self {
        Self {
            profile: Profile::pdfa3b(),
            limits: Limits::default(),
            structure: StructureLimits::default(),
        }
    }

    /// Work, decoded-byte and retained-byte limits for one run.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    pub fn validate(&self, bytes: &[u8]) -> ValidationReport {
        let mut budget = WorkBudget::new(self.limits);
        // The budget bounds the whole run, inventory construction included.
        let inventory = build_inventory(bytes, self.structure, &mut budget);
        let mut stop = None;
        let (parsing, inventory) = match inventory {
            Ok(inventory) => (Completeness::Complete, Ok(inventory)),
            Err(error) => {
                stop = Some(error.clone());
                let reason = if error.kind == SyntaxErrorKind::BudgetExhausted {
                    IncompleteReason::BudgetExhausted {
                        resource: BudgetKind::Work,
                    }
                } else if error.kind == SyntaxErrorKind::RetainedBudgetExhausted {
                    IncompleteReason::BudgetExhausted {
                        resource: BudgetKind::RetainedBytes,
                    }
                } else if error.is_inconclusive() {
                    IncompleteReason::Unsupported {
                        feature: error.detail,
                    }
                } else {
                    IncompleteReason::Malformed {
                        at: Provenance {
                            span: ByteSpan::new(error.offset, error.offset),
                            decoded: error.decoded,
                            ..Provenance::default()
                        },
                        detail: error.detail,
                    }
                };
                (Completeness::Incomplete(reason.clone()), Err(reason))
            }
        };
        let document = match &inventory {
            Ok(inventory) => Document::open(
                bytes,
                inventory,
                RevisionPolicy::Latest,
                OpenOptions::default().with_limits(self.structure),
            )
            .map_err(|_| IncompleteReason::Unsupported {
                feature: "document could not be opened",
            }),
            Err(reason) => Err(reason.clone()),
        };
        let mut verifier = Verifier::new(bytes, document.as_ref().map_err(Clone::clone));
        if let Some(stop) = stop {
            verifier = verifier.stopped_by(stop);
        }
        let report = evaluate(self.profile, &mut verifier, &parsing, &mut budget);
        to_report(&report)
    }
}

fn location(provenance: &Provenance) -> Option<Location> {
    let location = Location {
        object: provenance.object,
        span: provenance.span,
        decoded: provenance.decoded.map(|d| d.span),
        page: None,
    };
    (location != Location::default()).then_some(location)
}

fn to_report(report: &strictpdf_pdfa::ConformanceReport) -> ValidationReport {
    let mut findings = Vec::new();
    let mut rules = Vec::new();
    let mut coverage = Coverage {
        total_rules: report.total_rules,
        implemented: report.results.iter().filter(|r| !r.supplementary).count(),
        ..Coverage::default()
    };
    for result in &report.results {
        let (outcome, reason) = match &result.outcome {
            RuleOutcome::Passed => {
                coverage.passed += 1;
                (RuleOutcomeKind::Passed, None)
            }
            RuleOutcome::Failed(violations) => {
                coverage.failed += 1;
                for violation in violations {
                    findings.push(Finding {
                        rule_id: result.id.0.to_string(),
                        clause: Some(result.clause.0.to_string()),
                        description: format!("{} ({})", result.description, violation.message),
                        severity: Severity::Error,
                        location: location(&violation.provenance),
                    });
                }
                (RuleOutcomeKind::Failed, None)
            }
            RuleOutcome::NotApplicable => {
                coverage.not_applicable += 1;
                (RuleOutcomeKind::NotApplicable, None)
            }
            RuleOutcome::Indeterminate(reason) => {
                coverage.indeterminate += 1;
                (RuleOutcomeKind::Indeterminate, Some(format!("{reason:?}")))
            }
            _ => (RuleOutcomeKind::Unsupported, None),
        };
        rules.push(RuleSummary {
            rule_id: result.id.0.to_string(),
            outcome,
            reason,
        });
    }
    let status = match report.status {
        ConformanceStatus::Compliant => ValidationStatus::Compliant,
        ConformanceStatus::NonCompliant => ValidationStatus::NonCompliant,
        _ => ValidationStatus::Indeterminate,
    };
    ValidationReport {
        status,
        findings,
        rules,
        coverage,
    }
}
