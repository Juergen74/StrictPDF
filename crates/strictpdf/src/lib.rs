//! StrictPDF: strict, conservative PDF/A validation.
//!
//! This is the only crate intended for direct use.
//!
//! ```
//! let report = strictpdf::validate_pdfa3b(b"not a pdf");
//! assert_eq!(report.status, strictpdf::ValidationStatus::NonCompliant);
//! assert!(!report.is_compliant());
//! ```
//!
//! **Status:** the PDF/A-3b profile is only partly implemented, so no file
//! is reported `Compliant` yet. A `NonCompliant` result is always backed by a
//! confirmed violation. See `docs/MIGRATION_PLAN.md` for the milestones.

mod report;
mod validator;

pub use report::{
    Coverage, Finding, Location, RuleOutcomeKind, RuleSummary, Severity, ValidationReport,
    ValidationStatus,
};
pub use strictpdf_core::{ByteSpan, Limits, ObjRef};
pub use validator::{Validator, validate_pdfa3b};
