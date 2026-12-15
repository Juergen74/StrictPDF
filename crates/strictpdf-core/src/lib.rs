//! Shared primitives used by more than one StrictPDF crate.
//!
//! Kept deliberately tiny: a type belongs here only when at least two crates
//! need the *same* type. See `docs/ARCHITECTURE.md` section 4.1.
//!
//! Internal to StrictPDF: this crate makes no stability promise. Use the
//! `strictpdf` crate, whose API is kept stable from 1.0.

mod budget;
mod completeness;
mod ids;
mod provenance;

pub use budget::{BudgetKind, Exhausted, Limits, RetainedBudget, RetainedCharge, WorkBudget};
pub use completeness::{Completeness, IncompleteReason};
pub use ids::{ByteSpan, ObjRef, RevisionId};
pub use provenance::{DecodedSpan, Provenance};
