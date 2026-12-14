//! The Catalog's `/OutputIntents` (ISO 32000-1 §14.11.5).

use std::sync::Arc;

use strictpdf_core::{BudgetKind, Completeness, IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{CatalogError, Decoded, Deref, Document, Field, ResolvedObject, ValueRef};

use super::icc::{IccHeader, read_header};
use crate::{Facts, Observation};

/// The `/S` of an output intent.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum IntentSubtype {
    Name(Vec<u8>),
    /// Absent or null.
    Missing,
    /// Not a name, or given twice.
    Malformed,
}

/// The `/DestOutputProfile` of an output intent.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutputProfile {
    /// An indirect stream; `header` is its ICC header.
    Stream {
        reference: ObjRef,
        header: IccHeader,
    },
    /// A direct value, a reference to a non-stream, or the key twice.
    NotIndirectStream,
}

/// One output intent dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputIntentFact {
    /// Position in the `/OutputIntents` array.
    pub index: usize,
    pub subtype: IntentSubtype,
    /// `None` when the intent has no profile (absent or null).
    pub profile: Option<OutputProfile>,
    /// `/DestOutputProfileRef` is present with a non-null value.
    pub profile_ref: bool,
}

fn malformed(at: Provenance, detail: &'static str) -> IncompleteReason {
    IncompleteReason::Malformed { at, detail }
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> Facts<OutputIntentFact> {
    let catalog = match document.catalog(budget) {
        Ok(catalog) => catalog,
        Err(CatalogError::Incomplete(reason)) => return Facts::unknown(reason),
        Err(_) => {
            return Facts::unknown(malformed(
                Provenance::default(),
                "document has no usable Catalog",
            ));
        }
    };
    let origin = catalog.object.origin;
    let array = match document.field(catalog.dictionary(), b"OutputIntents", budget) {
        Field::Absent | Field::Present(_, Deref::Null(_)) => return Facts::complete(Vec::new()),
        Field::Present(_, Deref::Value(value)) => value,
        Field::Duplicate(first, _) => {
            return Facts::unknown(malformed(
                origin.provenance_of(first.key_span),
                "Catalog OutputIntents given twice",
            ));
        }
        Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
            return Facts::unknown(reason);
        }
        _ => {
            return Facts::unknown(IncompleteReason::Unsupported {
                feature: "unknown field outcome",
            });
        }
    };
    let array_origin = array.object().map_or(origin, |o| o.origin);
    let Some(items) = array.value().as_array() else {
        return Facts::unknown(malformed(
            array_origin.provenance_of(array.value().span),
            "Catalog OutputIntents is not an array",
        ));
    };
    let mut observations = Vec::with_capacity(items.len());
    let mut completeness = Completeness::Complete;
    let gap = |reason: IncompleteReason, completeness: &mut Completeness| {
        if completeness.is_complete() {
            *completeness = Completeness::Incomplete(reason);
        }
    };
    for (index, item) in items.iter().enumerate() {
        if let Err(e) = budget.charge(BudgetKind::Work, 1) {
            gap(
                IncompleteReason::BudgetExhausted { resource: e.kind },
                &mut completeness,
            );
            break;
        }
        let at = array_origin.provenance_of(item.span);
        let intent = match document.deref(item, budget) {
            Deref::Value(value) => value,
            Deref::Incomplete(reason) => {
                gap(reason, &mut completeness);
                continue;
            }
            _ => {
                gap(malformed(at, "output intent is null"), &mut completeness);
                continue;
            }
        };
        let Some(dictionary) = intent
            .value()
            .as_dictionary()
            .filter(|_| intent.object().is_none_or(|o| o.stream.is_none()))
        else {
            gap(
                malformed(at, "output intent is not a dictionary"),
                &mut completeness,
            );
            continue;
        };
        let provenance = intent.object().map_or(at, |o| o.origin.provenance());
        let subtype = match document.field(dictionary, b"S", budget) {
            Field::Absent | Field::Present(_, Deref::Null(_)) => IntentSubtype::Missing,
            Field::Present(_, Deref::Value(v)) => {
                v.value().as_name().map_or(IntentSubtype::Malformed, |n| {
                    IntentSubtype::Name(n.to_vec())
                })
            }
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                gap(reason, &mut completeness);
                continue;
            }
            _ => IntentSubtype::Malformed,
        };
        let profile_ref = match document.field(dictionary, b"DestOutputProfileRef", budget) {
            Field::Absent | Field::Present(_, Deref::Null(_)) => false,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                gap(reason, &mut completeness);
                continue;
            }
            _ => true,
        };
        let profile = match document.field(dictionary, b"DestOutputProfile", budget) {
            Field::Absent | Field::Present(_, Deref::Null(_)) => None,
            Field::Present(entry, Deref::Value(value)) if entry.value.as_reference().is_some() => {
                match stream_of(&value) {
                    Some(stream) => match header(document, stream, budget) {
                        Ok(header) => Some(OutputProfile::Stream {
                            reference: stream.origin.id,
                            header,
                        }),
                        Err(reason) => {
                            gap(reason, &mut completeness);
                            continue;
                        }
                    },
                    None => Some(OutputProfile::NotIndirectStream),
                }
            }
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                gap(reason, &mut completeness);
                continue;
            }
            _ => Some(OutputProfile::NotIndirectStream),
        };
        observations.push(Observation {
            fact: OutputIntentFact {
                index,
                subtype,
                profile,
                profile_ref,
            },
            provenance,
        });
    }
    Facts {
        observations,
        completeness,
    }
}

fn stream_of<'v>(value: &'v ValueRef<'_>) -> Option<&'v Arc<ResolvedObject>> {
    value.object().filter(|o| o.stream.is_some())
}

/// The ICC header of a profile stream. A profile that cannot be decoded
/// or whose header is malformed leaves the intent unknown.
fn header(
    document: &Document<'_>,
    stream: &Arc<ResolvedObject>,
    budget: &mut WorkBudget,
) -> Result<IccHeader, IncompleteReason> {
    let access = document
        .stream(stream, budget)
        .ok_or(IncompleteReason::Unsupported {
            feature: "output profile that is not a stream",
        })?;
    let data = match document.decode(&access, budget) {
        Decoded::Data(data) => data,
        Decoded::Incomplete(reason) => return Err(reason),
        Decoded::Invalid { detail, at } => return Err(IncompleteReason::Malformed { at, detail }),
        _ => {
            return Err(IncompleteReason::Unsupported {
                feature: "output profile filter StrictPDF does not decode",
            });
        }
    };
    read_header(&data.bytes).map_err(|detail| IncompleteReason::Malformed {
        at: stream.origin.provenance(),
        detail,
    })
}
