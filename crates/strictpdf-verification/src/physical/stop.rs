//! The problem that stopped the parse, when it is a defect ISO 19005 names
//! itself. The file then has no inventory and no document, so no other
//! physical fact can show the defect: the parser's error is the fact.

use strictpdf_core::{ByteSpan, Provenance};
use strictpdf_parser::{SyntaxError, SyntaxErrorKind};

use crate::{Facts, Observation};

/// A structural defect that both stops the parse and breaks a §6.1 rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StructuralDefect {
    /// The `xref` keyword is not followed by exactly one EOL marker
    /// (§6.1.4).
    XrefKeywordEol,
    /// The `stream` keyword is followed by neither CR LF nor LF (§6.1.7.1).
    StreamKeywordEol,
    /// `endstream` is not preceded by an EOL marker (§6.1.7.1).
    EndstreamEol,
    /// `/Length` does not match the bytes before `endstream` (§6.1.7.1).
    StreamLength,
}

impl StructuralDefect {
    /// The defect a parser problem shows, if it is one ISO 19005 names.
    pub fn of(kind: SyntaxErrorKind) -> Option<Self> {
        match kind {
            SyntaxErrorKind::XrefKeywordEol => Some(Self::XrefKeywordEol),
            SyntaxErrorKind::InvalidStreamEol => Some(Self::StreamKeywordEol),
            SyntaxErrorKind::EndstreamEol => Some(Self::EndstreamEol),
            SyntaxErrorKind::StreamLength => Some(Self::StreamLength),
            _ => None,
        }
    }
}

/// The parse stopped at a named structural defect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseStopFact {
    pub defect: StructuralDefect,
    /// The parser's own description of the problem.
    pub detail: &'static str,
}

/// One observation when the parse stopped at a named defect; none when it
/// did not stop, or stopped at anything else. Always complete: the parser
/// reports exactly one problem.
pub(crate) fn collect(stop: Option<&SyntaxError>) -> Facts<ParseStopFact> {
    let observations = stop
        .and_then(|error| {
            let defect = StructuralDefect::of(error.kind)?;
            Some(Observation {
                fact: ParseStopFact {
                    defect,
                    detail: error.detail,
                },
                provenance: Provenance {
                    span: ByteSpan::new(error.offset, error.offset),
                    decoded: error.decoded,
                    ..Provenance::default()
                },
            })
        })
        .into_iter()
        .collect();
    Facts::complete(observations)
}
