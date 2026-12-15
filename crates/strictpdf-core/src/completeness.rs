use crate::{BudgetKind, ObjRef, Provenance};

/// Whether a result covers everything it claims to cover.
///
/// `Incomplete` is a first-class answer: higher layers must treat it as
/// "unknown", never as "absent" or "valid".
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Completeness {
    Complete,
    Incomplete(IncompleteReason),
}

impl Completeness {
    pub fn is_complete(&self) -> bool {
        matches!(self, Self::Complete)
    }

    /// Keeps the first reason: once incomplete, always incomplete.
    pub fn and(self, other: Self) -> Self {
        match self {
            Self::Complete => other,
            incomplete => incomplete,
        }
    }
}

/// Why something could not be established.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum IncompleteReason {
    /// A configured resource limit was reached.
    BudgetExhausted { resource: BudgetKind },
    /// A configured structure limit was reached: a size, count or depth
    /// cap rather than one of the run's budgets.
    LimitReached { detail: &'static str },
    /// The input uses a feature StrictPDF does not (yet) support.
    Unsupported { feature: &'static str },
    /// The input is malformed at this location.
    Malformed {
        at: Provenance,
        detail: &'static str,
    },
    /// A required object could not be resolved.
    Unresolvable { reference: ObjRef },
}
