//! What the trailers of the file's revisions say over time: encryption,
//! and whether the permanent file identifier stayed the same across
//! incremental updates (ISO 32000-1 §14.4).
//!
//! In 0.8 a changed permanent identifier marked the whole trailer invalid
//! and stopped every later stage (DESIGN_RATIONALE §2.5). Here it is one
//! fact among others.

use strictpdf_core::{IncompleteReason, Provenance, RevisionId, WorkBudget};
use strictpdf_document::{Document, TrailerField};
use strictpdf_parser::Lookup;

use super::file_id::{FileId, read};
use crate::{Facts, Observation};

/// Whether the trailer in effect declares encryption (ISO 32000-1 §7.6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EncryptionFact {
    /// An `/Encrypt` entry that is not `null`, in the trailer of `revision`.
    Declared { revision: RevisionId },
    /// No `/Encrypt`, or `null`.
    NotDeclared,
}

pub(crate) fn collect_encryption(document: &Document<'_>) -> Facts<EncryptionFact> {
    match &document.trailer().encrypt {
        TrailerField::Present(entry) if document.trailer().encrypt.value().is_some() => Facts::one(
            EncryptionFact::Declared {
                revision: entry.revision,
            },
            Provenance::at(entry.key_span).with_revision(entry.revision),
        ),
        TrailerField::Present(_) | TrailerField::Absent => Facts::one(
            EncryptionFact::NotDeclared,
            Provenance::default().with_revision(document.revision()),
        ),
        _ => Facts::unknown(IncompleteReason::Unsupported {
            feature: "duplicate trailer Encrypt",
        }),
    }
}

/// The first (permanent) file identifier of an update differs from the
/// one of the closest earlier revision that has an identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermanentIdChange {
    pub earlier: RevisionId,
    pub later: RevisionId,
    pub earlier_id: Vec<u8>,
    pub later_id: Vec<u8>,
}

/// One observation per change, oldest first; none when every revision
/// whose own trailer has a pair of identifiers agrees on the first one.
/// Revisions without an `/ID`, or with one that is not a pair of strings,
/// are skipped: they are other facts. References in a revision's trailer
/// are resolved in that revision's own cross-reference view.
pub(crate) fn collect_id_history(
    document: &Document<'_>,
    budget: &mut WorkBudget,
) -> Facts<PermanentIdChange> {
    let inventory = document.inventory();
    let mut previous: Option<(RevisionId, Vec<u8>)> = None;
    let mut observations = Vec::new();
    for revision in &inventory.revisions {
        let Lookup::Unique(entry) = revision.trailer().get(b"ID") else {
            continue;
        };
        let id = RevisionId(u32::try_from(revision.index).unwrap_or(u32::MAX));
        let view = match document.at_revision(id) {
            Ok(view) => view,
            Err(_) => {
                return Facts {
                    observations,
                    completeness: strictpdf_core::Completeness::Incomplete(
                        IncompleteReason::Unsupported {
                            feature: "earlier revision could not be opened",
                        },
                    ),
                };
            }
        };
        let first = match read(&view, &entry.value, budget) {
            Ok((FileId::Pair { first, .. }, _)) => first,
            Ok(_) => continue,
            Err(reason) => {
                return Facts {
                    observations,
                    completeness: strictpdf_core::Completeness::Incomplete(reason),
                };
            }
        };
        if let Some((earlier, earlier_id)) = &previous
            && *earlier_id != first
        {
            observations.push(Observation {
                fact: PermanentIdChange {
                    earlier: *earlier,
                    later: id,
                    earlier_id: earlier_id.clone(),
                    later_id: first.clone(),
                },
                provenance: Provenance::at(entry.value.span).with_revision(id),
            });
        }
        previous = Some((id, first));
    }
    Facts::complete(observations)
}
