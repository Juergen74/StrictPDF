//! Reading values through references, and dictionary fields.
//!
//! Decision (ISO 32000-1 §7.3.9, §7.3.10): an explicit `null`, and a
//! reference to a free, missing or wrong-generation object, all mean "no
//! value". They are returned as [`Deref::Null`] with the cause, so callers
//! treat them as absent but a check can still report a dangling reference.
//! The 0.8 reference left this undecided per module; it is decided once here.

use std::sync::Arc;

use strictpdf_core::{BudgetKind, IncompleteReason, ObjRef, RevisionId, WorkBudget};
use strictpdf_parser::{Dictionary, DictionaryEntry, Lookup, Value, ValueKind};

use crate::{Document, Resolution, ResolvedObject};

/// Longest chain of objects whose body is just a reference to the next.
const CHAIN_LIMIT: usize = 32;

/// Why a value counts as `null`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NullCause {
    /// The `null` object, written directly or as the body of an object.
    Explicit,
    /// A reference to an object whose effective entry is free.
    Free {
        reference: ObjRef,
        entry_revision: RevisionId,
    },
    /// A reference to an object number with no entry.
    Missing { reference: ObjRef },
    /// A reference whose generation differs from the entry's.
    GenerationMismatch {
        reference: ObjRef,
        found: u16,
        entry_revision: RevisionId,
    },
}

/// A non-null value: written in place, or the body of a resolved object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueRef<'v> {
    Direct(&'v Value),
    /// The body of the last object in the reference chain.
    Indirect(Arc<ResolvedObject>),
}

impl ValueRef<'_> {
    pub fn value(&self) -> &Value {
        match self {
            Self::Direct(value) => value,
            Self::Indirect(object) => &object.body,
        }
    }

    /// The resolved object, if the value was reached through a reference.
    pub fn object(&self) -> Option<&Arc<ResolvedObject>> {
        match self {
            Self::Direct(_) => None,
            Self::Indirect(object) => Some(object),
        }
    }
}

/// A value read through any references.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Deref<'v> {
    Value(ValueRef<'v>),
    Null(NullCause),
    Incomplete(IncompleteReason),
}

impl<'v> Deref<'v> {
    pub fn value(&self) -> Option<&Value> {
        match self {
            Self::Value(value) => Some(value.value()),
            Self::Null(_) | Self::Incomplete(_) => None,
        }
    }
}

/// A dictionary key that must appear at most once, read through references.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Field<'v> {
    /// The key is not in the dictionary.
    Absent,
    /// The key appears more than once; no value is chosen. The entries are
    /// the first two.
    Duplicate(&'v DictionaryEntry, &'v DictionaryEntry),
    /// The key appears once.
    Present(&'v DictionaryEntry, Deref<'v>),
    /// The dictionary could not be searched.
    Incomplete(IncompleteReason),
}

impl<'v> Field<'v> {
    /// The value, if the key is present once and not null.
    pub fn value(&self) -> Option<&Value> {
        match self {
            Self::Present(_, deref) => deref.value(),
            Self::Absent | Self::Duplicate(..) | Self::Incomplete(_) => None,
        }
    }

    /// Absent, or present with a null value (§7.3.7: equivalent).
    pub fn is_absent_or_null(&self) -> bool {
        matches!(self, Self::Absent | Self::Present(_, Deref::Null(_)))
    }
}

impl Document<'_> {
    /// Reads `value`, following references to their final target.
    ///
    /// A chain of objects whose body is a reference is followed up to 32
    /// links; a longer chain or a cycle is incomplete.
    pub fn deref<'v>(&self, value: &'v Value, budget: &mut WorkBudget) -> Deref<'v> {
        let mut reference = match &value.kind {
            ValueKind::Null => return Deref::Null(NullCause::Explicit),
            ValueKind::Reference(reference) => *reference,
            _ => return Deref::Value(ValueRef::Direct(value)),
        };
        let mut seen = Vec::new();
        loop {
            if seen.contains(&reference) || seen.len() >= CHAIN_LIMIT {
                return Deref::Incomplete(IncompleteReason::Unresolvable { reference });
            }
            seen.push(reference);
            let object = match self.resolve(reference, budget) {
                Resolution::Object(object) => object,
                Resolution::Free { entry_revision } => {
                    return Deref::Null(NullCause::Free {
                        reference,
                        entry_revision,
                    });
                }
                Resolution::Missing => return Deref::Null(NullCause::Missing { reference }),
                Resolution::GenerationMismatch {
                    found,
                    entry_revision,
                } => {
                    return Deref::Null(NullCause::GenerationMismatch {
                        reference,
                        found,
                        entry_revision,
                    });
                }
                Resolution::Incomplete(reason) => return Deref::Incomplete(reason),
            };
            match object.body.kind {
                ValueKind::Null => return Deref::Null(NullCause::Explicit),
                ValueKind::Reference(next) if object.stream.is_none() => reference = next,
                _ => return Deref::Value(ValueRef::Indirect(object)),
            }
        }
    }

    /// Reads `key` of `dictionary` through references. Charges one work
    /// unit per dictionary entry compared.
    pub fn field<'v>(
        &self,
        dictionary: &'v Dictionary,
        key: &[u8],
        budget: &mut WorkBudget,
    ) -> Field<'v> {
        let cost = u64::try_from(dictionary.len()).unwrap_or(u64::MAX);
        if let Err(e) = budget.charge(BudgetKind::Work, cost) {
            return Field::Incomplete(IncompleteReason::BudgetExhausted { resource: e.kind });
        }
        match dictionary.get(key) {
            Lookup::Missing => Field::Absent,
            Lookup::Duplicate(first, second) => Field::Duplicate(first, second),
            Lookup::Unique(entry) => Field::Present(entry, self.deref(&entry.value, budget)),
        }
    }
}
