//! The validation pipeline: parser, document, verification, PDF/A rules.

use strictpdf_core::{
    BudgetKind, ByteSpan, Completeness, IncompleteReason, Provenance, WorkBudget,
};
use strictpdf_document::{Document, OpenOptions, RevisionPolicy};
use strictpdf_parser::{SyntaxErrorKind, build_inventory};
use strictpdf_pdfa::{ConformanceStatus, Profile, RuleOutcome, evaluate};
use strictpdf_verification::Verifier;

use crate::Limits;
use crate::report::{
    self, Coverage, DecodedSpan, Finding, Location, ObjRef, Reason, Resource, RuleOutcome as Kind,
    RuleSummary, ValidationReport, ValidationStatus,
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
    associated_files: bool,
}

impl Validator {
    pub fn pdfa3b() -> Self {
        Self {
            profile: Profile::pdfa3b(),
            limits: Limits::default(),
            associated_files: false,
        }
    }

    /// The limits for each run; see [`Limits`].
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Also return the document's embedded files, with their decoded data,
    /// and its Factur-X metadata, in [`ValidationReport::associated_files`].
    /// Off by default. The validation result does not change.
    ///
    /// The files are read in the same run, within the same [`Limits`]; the
    /// data returned is capped by [`Limits::associated_file_bytes`].
    ///
    /// ```
    /// let validator = strictpdf::Validator::pdfa3b().with_associated_files(true);
    /// let report = validator.validate(b"not a pdf");
    /// let files = report.associated_files.unwrap_or_default();
    /// assert!(files.files.is_empty());
    /// assert!(files.incomplete.is_some());
    /// ```
    pub fn with_associated_files(mut self, enabled: bool) -> Self {
        self.associated_files = enabled;
        self
    }

    pub fn validate(&self, bytes: &[u8]) -> ValidationReport {
        let mut budget = WorkBudget::new(self.limits.budget());
        // The budget bounds the whole run, inventory construction included.
        let structure = self.limits.structure();
        let inventory = build_inventory(bytes, structure, &mut budget);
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
                } else if matches!(
                    error.kind,
                    SyntaxErrorKind::ResourceLimit | SyntaxErrorKind::NestingLimit
                ) {
                    IncompleteReason::LimitReached {
                        detail: error.detail,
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
                OpenOptions::default()
                    .with_limits(structure)
                    .with_page_tree_limits(self.limits.page_tree()),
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
        let mut report = to_report(&report, &parsing);
        if self.associated_files {
            // After the rules, so that reading the files cannot take budget
            // the rules needed.
            report.associated_files = Some(crate::associated::collect(
                &mut verifier,
                self.limits.associated_file_bytes,
                &mut budget,
            ));
        }
        report
    }
}

pub(crate) fn obj(r: strictpdf_core::ObjRef) -> ObjRef {
    ObjRef::new(r.num, r.generation)
}

fn span(s: ByteSpan) -> report::ByteSpan {
    report::ByteSpan {
        start: s.start,
        end: s.end,
    }
}

fn location(provenance: &Provenance) -> Option<Location> {
    let location = Location {
        object: provenance.object.map(obj),
        span: provenance.span.map(span),
        decoded: provenance.decoded.map(|d| DecodedSpan {
            stream: obj(d.stream),
            span: span(d.span),
        }),
    };
    (location != Location::default()).then_some(location)
}

pub(crate) fn reason(reason: &IncompleteReason) -> Reason {
    match reason {
        IncompleteReason::BudgetExhausted { resource } => Reason::LimitReached {
            resource: match resource {
                BudgetKind::DecodedBytes => Resource::DecodedBytes,
                BudgetKind::RetainedBytes => Resource::RetainedBytes,
                _ => Resource::Work,
            },
        },
        IncompleteReason::LimitReached { detail } => Reason::StructureLimit {
            detail: (*detail).to_string(),
        },
        IncompleteReason::Unsupported { feature } => Reason::Unsupported {
            feature: (*feature).to_string(),
        },
        IncompleteReason::Malformed { at, detail } => Reason::Malformed {
            location: location(at).unwrap_or_default(),
            detail: (*detail).to_string(),
        },
        IncompleteReason::Unresolvable { reference } => Reason::Unresolvable {
            object: obj(*reference),
        },
        // A reason added to core later: say so rather than guess.
        other => Reason::Unsupported {
            feature: format!("{other:?}"),
        },
    }
}

fn to_report(
    report: &strictpdf_pdfa::ConformanceReport,
    parsing: &Completeness,
) -> ValidationReport {
    let mut findings = Vec::new();
    let mut rules = Vec::new();
    let mut coverage = Coverage {
        total_rules: report.total_rules,
        ..Coverage::default()
    };
    for result in &report.results {
        let (outcome, why) = match &result.outcome {
            RuleOutcome::Passed => (Kind::Passed, None),
            RuleOutcome::Failed(violations) => {
                for violation in violations {
                    findings.push(Finding {
                        rule_id: result.id.0.to_string(),
                        clause: result.clause.0.to_string(),
                        description: result.description.to_string(),
                        message: violation.message.clone(),
                        location: location(&violation.provenance),
                    });
                }
                (Kind::Failed, None)
            }
            RuleOutcome::NotApplicable => (Kind::NotApplicable, None),
            RuleOutcome::Indeterminate(r) => (Kind::Indeterminate, Some(reason(r))),
            _ => (Kind::Unsupported, None),
        };
        if !result.supplementary {
            coverage.implemented += 1;
            let count = match outcome {
                Kind::Passed => &mut coverage.passed,
                Kind::Failed => &mut coverage.failed,
                Kind::Indeterminate => &mut coverage.indeterminate,
                Kind::NotApplicable => &mut coverage.not_applicable,
                _ => &mut coverage.unsupported,
            };
            *count += 1;
        }
        rules.push(RuleSummary {
            rule_id: result.id.0.to_string(),
            clause: result.clause.0.to_string(),
            outcome,
            reason: why,
            supplementary: result.supplementary,
        });
    }
    let status = match report.status {
        ConformanceStatus::Compliant => ValidationStatus::Compliant,
        ConformanceStatus::NonCompliant => ValidationStatus::NonCompliant,
        _ => ValidationStatus::Indeterminate,
    };
    let parsing = match parsing {
        Completeness::Incomplete(r) => Some(reason(r)),
        _ => None,
    };
    ValidationReport {
        profile: report.profile.to_string(),
        status,
        parsing,
        findings,
        rules,
        coverage,
        associated_files: None,
    }
}
