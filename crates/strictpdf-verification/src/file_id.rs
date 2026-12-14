//! The file identifier in the file trailer (ISO 32000-1 §14.4, Table 15).

use strictpdf_core::{Completeness, IncompleteReason, ObjRef, Provenance, RevisionId, WorkBudget};
use strictpdf_document::{Deref, Document, TrailerField};
use strictpdf_parser::ValueKind;

use crate::Facts;

/// What the `/ID` entry of a trailer holds.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileId {
    /// The trailer has no `/ID`. `earlier` names the newest earlier
    /// revision whose trailer has one, if any.
    Absent { earlier: Option<RevisionId> },
    /// An array of exactly two strings, with their decoded byte lengths.
    Pair { first: Vec<u8>, second: Vec<u8> },
    /// Anything else: not an array, wrong length, or an element that is not
    /// a string (`null` and dangling references included).
    NotAPairOfStrings,
}

/// The file identifier of the trailer of one revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIdFact {
    /// The revision whose own trailer was examined.
    pub revision: RevisionId,
    pub id: FileId,
    /// Elements reached through indirect references, if any.
    pub indirect: Vec<ObjRef>,
}

/// The `/ID` of the selected revision's own trailer: the file trailer when
/// the document shows the latest revision.
pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> Facts<FileIdFact> {
    let revision = document.revision();
    let entry = match &document.trailer().id {
        TrailerField::Absent => {
            return Facts::one(
                FileIdFact {
                    revision,
                    id: FileId::Absent { earlier: None },
                    indirect: Vec::new(),
                },
                Provenance::default().with_revision(revision),
            );
        }
        TrailerField::Present(entry) if entry.revision != revision => {
            return Facts::one(
                FileIdFact {
                    revision,
                    id: FileId::Absent {
                        earlier: Some(entry.revision),
                    },
                    indirect: Vec::new(),
                },
                Provenance::default().with_revision(revision),
            );
        }
        TrailerField::Present(entry) => entry,
        _ => {
            return Facts::unknown(IncompleteReason::Unsupported {
                feature: "duplicate trailer ID",
            });
        }
    };
    let provenance = Provenance::at(entry.value.span).with_revision(revision);
    let fact = |id, indirect| FileIdFact {
        revision,
        id,
        indirect,
    };
    let Some([first, second]) = entry
        .value
        .as_array()
        .and_then(|a| <&[_; 2]>::try_from(a).ok())
    else {
        return Facts::one(fact(FileId::NotAPairOfStrings, Vec::new()), provenance);
    };
    let mut indirect = Vec::new();
    let mut strings = Vec::new();
    for element in [first, second] {
        if let Some(reference) = element.as_reference() {
            indirect.push(reference);
        }
        match document.deref(element, budget) {
            Deref::Value(value) => match &value.value().kind {
                ValueKind::String(string) => strings.push(string.bytes.clone()),
                _ => {
                    return Facts::one(fact(FileId::NotAPairOfStrings, indirect), provenance);
                }
            },
            Deref::Null(_) => {
                return Facts::one(fact(FileId::NotAPairOfStrings, indirect), provenance);
            }
            Deref::Incomplete(reason) => {
                return Facts {
                    observations: Vec::new(),
                    completeness: Completeness::Incomplete(reason),
                };
            }
            _ => {
                return Facts::unknown(IncompleteReason::Unsupported {
                    feature: "unknown dereference outcome",
                });
            }
        }
    }
    let second = strings.pop().unwrap_or_default();
    let first = strings.pop().unwrap_or_default();
    Facts::one(fact(FileId::Pair { first, second }, indirect), provenance)
}
