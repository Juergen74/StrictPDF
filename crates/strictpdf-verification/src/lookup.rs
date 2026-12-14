//! Reading dictionaries through references while noting the first gap,
//! shared by the walks over Catalog-rooted trees.

use strictpdf_core::{Completeness, IncompleteReason, Provenance, WorkBudget};
use strictpdf_document::{Deref, Document, Field, ObjectOrigin, ValueRef};
use strictpdf_parser::Dictionary;

use crate::{Facts, Observation};

/// The first gap of a family.
#[derive(Default)]
pub(crate) struct Gap(Option<IncompleteReason>);

impl Gap {
    pub(crate) fn note(&mut self, reason: IncompleteReason) {
        self.0.get_or_insert(reason);
    }

    pub(crate) fn facts<T>(self, observations: Vec<Observation<T>>) -> Facts<T> {
        Facts {
            observations,
            completeness: self
                .0
                .map_or(Completeness::Complete, Completeness::Incomplete),
        }
    }
}

/// Reads `key` through references: `None` when absent or null, or when
/// it could not be read (the gap is noted).
pub(crate) fn read<'v>(
    document: &Document<'_>,
    dictionary: &'v Dictionary,
    key: &[u8],
    origin: ObjectOrigin,
    gap: &mut Gap,
    budget: &mut WorkBudget,
) -> Option<ValueRef<'v>> {
    match document.field(dictionary, key, budget) {
        Field::Present(_, Deref::Value(value)) => Some(value),
        Field::Absent | Field::Present(_, Deref::Null(_)) => None,
        Field::Duplicate(first, _) => {
            gap.note(IncompleteReason::Malformed {
                at: origin.provenance_of(first.key_span),
                detail: "dictionary key given twice",
            });
            None
        }
        Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
            gap.note(reason);
            None
        }
        _ => {
            gap.note(IncompleteReason::Unsupported {
                feature: "unknown field outcome",
            });
            None
        }
    }
}

pub(crate) fn dictionary_of<'v>(value: &'v ValueRef<'_>) -> Option<&'v Dictionary> {
    value
        .value()
        .as_dictionary()
        .filter(|_| value.object().is_none_or(|o| o.stream.is_none()))
}

pub(crate) fn origin_of(value: &ValueRef<'_>, container: ObjectOrigin) -> ObjectOrigin {
    value.object().map_or(container, |o| o.origin)
}

pub(crate) fn provenance(value: &ValueRef<'_>, container: ObjectOrigin) -> Provenance {
    match value.object() {
        Some(object) => object.origin.provenance(),
        None => container.provenance_of(value.value().span),
    }
}
