//! The file identifier in the file trailer (ISO 32000-1 §14.4, Table 15).

use strictpdf_core::{IncompleteReason, ObjRef, Provenance, RevisionId, WorkBudget};
use strictpdf_document::{Deref, Document, TrailerField};
use strictpdf_parser::{Value, ValueKind};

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
    match read(document, &entry.value, budget) {
        Ok((id, indirect)) => Facts::one(
            FileIdFact {
                revision,
                id,
                indirect,
            },
            provenance,
        ),
        Err(reason) => Facts::unknown(reason),
    }
}

/// Reads an `/ID` value: a pair of strings or not, and the references
/// followed to get there. References are resolved in `document`'s view.
pub(crate) fn read(
    document: &Document<'_>,
    value: &Value,
    budget: &mut WorkBudget,
) -> Result<(FileId, Vec<ObjRef>), IncompleteReason> {
    let Some([first, second]) = value.as_array().and_then(|a| <&[_; 2]>::try_from(a).ok()) else {
        return Ok((FileId::NotAPairOfStrings, Vec::new()));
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
                _ => return Ok((FileId::NotAPairOfStrings, indirect)),
            },
            Deref::Null(_) => return Ok((FileId::NotAPairOfStrings, indirect)),
            Deref::Incomplete(reason) => return Err(reason),
            _ => {
                return Err(IncompleteReason::Unsupported {
                    feature: "unknown dereference outcome",
                });
            }
        }
    }
    let second = strings.pop().unwrap_or_default();
    let first = strings.pop().unwrap_or_default();
    Ok((FileId::Pair { first, second }, indirect))
}
