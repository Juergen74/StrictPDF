//! Counts over the cross-reference view of the selected revision.

use strictpdf_core::{Provenance, RevisionId, WorkBudget};
use strictpdf_document::Document;
use strictpdf_parser::EntryKind;

use crate::Facts;

/// How many objects the selected revision's cross-reference view defines
/// (ISO 32000-1 §7.5.4, §7.5.8). Newer entries hide older ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectCountFact {
    pub revision: RevisionId,
    /// In-use entries (`n` rows and type 1 stream entries).
    pub in_use: u64,
    /// Objects stored in object streams (type 2 entries).
    pub compressed: u64,
    /// Free entries, object 0 included.
    pub free: u64,
    /// The highest object number with an entry.
    pub highest: u32,
}

impl ObjectCountFact {
    /// Objects that exist: in use or compressed.
    pub fn defined(&self) -> u64 {
        self.in_use + self.compressed
    }
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> Facts<ObjectCountFact> {
    let entries = match document.entries(budget) {
        Ok(entries) => entries,
        Err(reason) => return Facts::unknown(reason),
    };
    let mut fact = ObjectCountFact {
        revision: document.revision(),
        in_use: 0,
        compressed: 0,
        free: 0,
        highest: entries.keys().next_back().copied().unwrap_or(0),
    };
    for entry in entries.values() {
        match entry.entry.kind {
            EntryKind::InUse { .. } => fact.in_use += 1,
            EntryKind::Compressed { .. } => fact.compressed += 1,
            EntryKind::Free { .. } => fact.free += 1,
        }
    }
    Facts::one(
        fact,
        Provenance::default().with_revision(document.revision()),
    )
}
