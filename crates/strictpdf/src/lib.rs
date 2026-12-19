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
//! **Status:** all 146 rules of the PDF/A-3b profile are evaluated. A file
//! is `Compliant` only when parsing is complete and every rule passed or does
//! not apply. A `NonCompliant` result is always backed by a confirmed
//! violation. See `docs/MIGRATION_PLAN.md` for the milestones.

mod associated;
mod limits;
mod report;
mod validator;

pub use associated::{AssociatedFile, AssociatedFiles, FacturX, FileContents, FileParams};
pub use limits::Limits;
pub use report::{
    ByteSpan, Coverage, DecodedSpan, Finding, Location, ObjRef, Reason, Resource, RuleOutcome,
    RuleSummary, ValidationReport, ValidationStatus,
};
pub use validator::{Validator, validate_pdfa3b};
