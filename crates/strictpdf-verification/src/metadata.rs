//! The Catalog's `/Metadata` entry (ISO 32000-1 §14.3.2).

use strictpdf_core::{IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{CatalogError, Deref, Document, Field, NullCause};

use crate::Facts;

/// What the Catalog's `/Metadata` entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CatalogMetadataFact {
    /// No `/Metadata` key.
    Absent,
    /// The value is `null`, or a reference to nothing.
    Null(NullCause),
    /// More than one `/Metadata` key; no value is chosen.
    Duplicate,
    /// A stream, reached through `reference`.
    Stream { reference: ObjRef },
    /// Not a stream: a direct value or a reference to a non-stream object.
    NotAStream { reference: Option<ObjRef> },
}

pub(crate) fn collect(
    document: &Document<'_>,
    budget: &mut WorkBudget,
) -> Facts<CatalogMetadataFact> {
    let catalog = match document.catalog(budget) {
        Ok(catalog) => catalog,
        Err(CatalogError::Incomplete(reason)) => return Facts::unknown(reason),
        // Without a Catalog the question has no subject; that the Catalog
        // is unusable is a separate document fact, not a metadata one.
        Err(_) => {
            return Facts::unknown(IncompleteReason::Malformed {
                at: Provenance::default(),
                detail: "document has no usable Catalog",
            });
        }
    };
    let origin = catalog.object.origin;
    let at_catalog = origin.provenance();
    let (fact, provenance) = match document.field(catalog.dictionary(), b"Metadata", budget) {
        Field::Absent => (CatalogMetadataFact::Absent, at_catalog),
        Field::Duplicate(first, _) => (
            CatalogMetadataFact::Duplicate,
            origin.provenance_of(first.key_span),
        ),
        Field::Present(entry, deref) => {
            let at = origin.provenance_of(entry.value.span);
            match deref {
                Deref::Null(cause) => (CatalogMetadataFact::Null(cause), at),
                Deref::Incomplete(reason) => return Facts::unknown(reason),
                Deref::Value(value) => match value.object() {
                    Some(object) if object.stream.is_some() => (
                        CatalogMetadataFact::Stream {
                            reference: object.origin.id,
                        },
                        object.origin.provenance(),
                    ),
                    Some(object) => (
                        CatalogMetadataFact::NotAStream {
                            reference: Some(object.origin.id),
                        },
                        object.origin.provenance(),
                    ),
                    None => (CatalogMetadataFact::NotAStream { reference: None }, at),
                },
                _ => {
                    return Facts::unknown(IncompleteReason::Unsupported {
                        feature: "unknown dereference outcome",
                    });
                }
            }
        }
        Field::Incomplete(reason) => return Facts::unknown(reason),
        _ => {
            return Facts::unknown(IncompleteReason::Unsupported {
                feature: "unknown field outcome",
            });
        }
    };
    Facts::one(fact, provenance)
}
