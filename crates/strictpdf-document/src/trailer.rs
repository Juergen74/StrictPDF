//! The effective trailer: document-level trailer entries in effect for the
//! selected revision (ISO 32000-1 §7.5.5, §7.5.6).
//!
//! An update's trailer should repeat every entry of the previous one except
//! `/Prev`. When it does not, the newest revision that has the key provides
//! it, and the entry records which revision that was, so a check that cares
//! where a value came from can tell a carried value from a repeated one.
//! Section keys of xref-stream dictionaries (`/W`, `/Index`, ...) are not
//! document entries and are never carried.

use strictpdf_core::{ByteSpan, RevisionId};
use strictpdf_parser::{Inventory, Lookup, Value, ValueKind};

use crate::document::revision_id;

/// A trailer entry and where it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrailerEntry {
    pub value: Value,
    /// The revision whose trailer holds this entry.
    pub revision: RevisionId,
    /// Span of the `/Key` token.
    pub key_span: ByteSpan,
}

/// One document-level trailer key, as seen from the selected revision.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TrailerField {
    /// No revision up to the selected one has the key.
    Absent,
    Present(TrailerEntry),
    /// The newest trailer that has the key has it more than once. Neither
    /// value is used: ISO 32000-1 gives no rule for picking one. The parser
    /// rejects such trailers today, so this is a guard, not a code path.
    Duplicate {
        revision: RevisionId,
        first: ByteSpan,
        second: ByteSpan,
    },
}

impl TrailerField {
    pub fn is_absent(&self) -> bool {
        matches!(self, Self::Absent)
    }

    /// The entry, if the key is present exactly once.
    pub fn entry(&self) -> Option<&TrailerEntry> {
        match self {
            Self::Present(entry) => Some(entry),
            Self::Absent | Self::Duplicate { .. } => None,
        }
    }

    /// The value, if the key is present exactly once and not `null`.
    pub fn value(&self) -> Option<&Value> {
        self.entry()
            .map(|entry| &entry.value)
            .filter(|value| !matches!(value.kind, ValueKind::Null))
    }
}

/// The document-level trailer entries in effect for the selected revision.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EffectiveTrailer {
    pub size: TrailerField,
    pub root: TrailerField,
    pub info: TrailerField,
    pub id: TrailerField,
    pub encrypt: TrailerField,
}

impl EffectiveTrailer {
    pub(crate) fn derive(inventory: &Inventory, selected: usize) -> Self {
        let field = |key: &[u8]| -> TrailerField {
            for revision in inventory.revisions.iter().take(selected + 1).rev() {
                let id = revision_id(revision.index);
                match revision.trailer().get(key) {
                    Lookup::Missing => {}
                    Lookup::Unique(entry) => {
                        return TrailerField::Present(TrailerEntry {
                            value: entry.value.clone(),
                            revision: id,
                            key_span: entry.key_span,
                        });
                    }
                    Lookup::Duplicate(first, second) => {
                        return TrailerField::Duplicate {
                            revision: id,
                            first: first.key_span,
                            second: second.key_span,
                        };
                    }
                }
            }
            TrailerField::Absent
        };
        Self {
            size: field(b"Size"),
            root: field(b"Root"),
            info: field(b"Info"),
            id: field(b"ID"),
            encrypt: field(b"Encrypt"),
        }
    }
}
