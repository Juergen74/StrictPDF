//! The end of the file: what follows the last `%%EOF` marker (ISO 32000-1
//! §7.5.5).

use strictpdf_core::{ByteSpan, IncompleteReason, Provenance, RevisionId};
use strictpdf_document::Document;

use super::{Eol, eol_at};
use crate::Facts;

/// The bytes after the `%%EOF` of the newest revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileEndFact {
    /// The final `%%EOF` marker.
    pub eof: ByteSpan,
    /// Everything after it, to the end of the input (possibly empty).
    pub tail: ByteSpan,
    /// The EOL marker the tail starts with, if any.
    pub leading_eol: Option<Eol>,
}

impl FileEndFact {
    /// Bytes after the marker that are not its single optional EOL.
    pub fn extra_bytes(&self) -> usize {
        self.tail.len() - self.leading_eol.map_or(0, Eol::len)
    }
}

pub(crate) fn collect(document: &Document<'_>) -> Facts<FileEndFact> {
    let input = document.input();
    let inventory = document.inventory();
    let Some(last) = inventory.revisions.last() else {
        return Facts::unknown(IncompleteReason::Unsupported {
            feature: "inventory without revisions",
        });
    };
    let eof = last.footer.eof;
    let tail = ByteSpan {
        start: eof.end,
        end: input.len(),
    };
    let leading_eol = eol_at(input, eof.end);
    let fact = FileEndFact {
        eof,
        tail,
        leading_eol,
    };
    let span = if fact.extra_bytes() == 0 {
        eof
    } else {
        let start = eof.end + leading_eol.map_or(0, Eol::len);
        ByteSpan {
            start,
            end: input.len(),
        }
    };
    let revision = RevisionId(u32::try_from(last.index).unwrap_or(u32::MAX));
    Facts::one(fact, Provenance::at(span).with_revision(revision))
}
