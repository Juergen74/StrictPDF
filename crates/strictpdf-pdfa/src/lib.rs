//! Facts to normative outcomes: the ISO 19005-3 rule catalogue, applicability,
//! evaluation and conformance aggregation.
//!
//! Rules read facts from `strictpdf-verification` and decide. They never
//! look at bytes or objects themselves. Rule ids are those of the pinned
//! veraPDF PDF/A-3B profile (`docs/knowledge/PDFA_RULE_NOTES.md`).
//!
//! See `docs/ARCHITECTURE.md` section 4.6.
//!
//! Internal to StrictPDF: this crate makes no stability promise. Use the
//! `strictpdf` crate, whose API is kept stable from 1.0.

mod evaluate;
mod profile;
mod rule;
mod rules;

pub use evaluate::{ConformanceReport, ConformanceStatus, RuleResult, evaluate, status};
pub use profile::Profile;
pub use rule::{Clause, Rule, RuleId, RuleOutcome, Violation};
