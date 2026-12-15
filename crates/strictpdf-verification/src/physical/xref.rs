//! Classic cross-reference tables (ISO 32000-1 §7.5.4): how the `xref`
//! keyword line ends, in every revision of the file.

use strictpdf_core::{ByteSpan, Provenance, RevisionId};
use strictpdf_document::Document;
use strictpdf_parser::Section;

use super::{Eol, eol_at};
use crate::{Facts, Observation};

/// The bytes between the `xref` keyword of a classic table and its first
/// subsection header (or its `trailer` keyword when it has none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XrefKeywordFact {
    /// The revision whose section this is.
    pub revision: RevisionId,
    pub keyword: ByteSpan,
    /// Everything between the keyword and the next token.
    pub separator: ByteSpan,
    /// The EOL marker the separator starts with, if any.
    pub leading_eol: Option<Eol>,
}

impl XrefKeywordFact {
    /// True when the separator is exactly one EOL marker.
    pub fn is_single_eol(&self) -> bool {
        self.leading_eol
            .is_some_and(|eol| eol.len() == self.separator.len())
    }
}

/// One observation per classic table, oldest revision first (a linearized
/// file's first revision has two, in file order). Files whose
/// revisions all use cross-reference streams have none.
pub(crate) fn collect(document: &Document<'_>) -> Facts<XrefKeywordFact> {
    let input = document.input();
    let mut observations = Vec::new();
    let sections = document
        .inventory()
        .revisions
        .iter()
        .flat_map(|revision| revision.sections().map(move |section| (revision, section)));
    for (revision, section) in sections {
        let Section::Classic(section) = section else {
            continue;
        };
        let next = section
            .subsections
            .first()
            .map_or(section.trailer_keyword.start, |s| s.header.start);
        let separator = ByteSpan {
            start: section.xref.end,
            end: next.max(section.xref.end),
        };
        let id = RevisionId(u32::try_from(revision.index).unwrap_or(u32::MAX));
        let fact = XrefKeywordFact {
            revision: id,
            keyword: section.xref,
            separator,
            leading_eol: eol_at(input, separator.start).filter(|e| e.len() <= separator.len()),
        };
        let span = if fact.is_single_eol() {
            section.xref
        } else {
            separator
        };
        observations.push(Observation {
            fact,
            provenance: Provenance::at(span).with_revision(id),
        });
    }
    Facts::complete(observations)
}
