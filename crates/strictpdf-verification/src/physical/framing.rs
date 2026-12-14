//! How every indirect object written directly in the file is framed by
//! white space (ISO 32000-1 §7.3.10): `n g obj` … `endobj`.
//!
//! Objects inside object streams have no such framing and are not listed.

use strictpdf_core::{
    BudgetKind, ByteSpan, IncompleteReason, ObjRef, Provenance, RevisionId, WorkBudget,
};
use strictpdf_document::Document;
use strictpdf_parser::PhysicalObject;
use strictpdf_parser::lexer::{Lexer, LexerLimits, TokenKind, is_whitespace};

use super::{eol_at, eol_before};
use crate::{Facts, Observation};

/// The bytes between two tokens of an object header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub span: ByteSpan,
    /// Exactly one white-space character (no comment, no second byte).
    pub single_whitespace: bool,
}

/// The white space around one directly written indirect object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectFramingFact {
    pub object: ObjRef,
    /// The revision whose bytes contain the object.
    pub revision: RevisionId,
    pub span: ByteSpan,
    /// The byte before the object number is CR or LF.
    pub eol_before: bool,
    /// Between the object number and the generation number.
    pub number_gap: Gap,
    /// Between the generation number and `obj`.
    pub generation_gap: Gap,
    /// `obj` is directly followed by an EOL marker.
    pub eol_after_obj: bool,
    /// `endobj` is directly preceded by CR or LF.
    pub eol_before_endobj: bool,
    /// `endobj` is directly followed by an EOL marker.
    pub eol_after_endobj: bool,
}

impl ObjectFramingFact {
    /// The first place, in file order, where the framing is not a single
    /// white-space byte between header tokens or an EOL around the
    /// keywords; `None` when there is none.
    pub fn first_irregularity(&self) -> Option<ByteSpan> {
        let start = self.span.start;
        let endobj = self.span.end.saturating_sub(6);
        let one = |at: usize| ByteSpan {
            start: at,
            end: at + 1,
        };
        if !self.eol_before {
            return Some(one(start.saturating_sub(1)));
        }
        for gap in [self.number_gap, self.generation_gap] {
            if !gap.single_whitespace {
                return Some(gap.span);
            }
        }
        if !self.eol_after_obj {
            return Some(one(self.generation_gap.span.end + 3));
        }
        if !self.eol_before_endobj {
            return Some(one(endobj.saturating_sub(1)));
        }
        if !self.eol_after_endobj {
            return Some(one(self.span.end));
        }
        None
    }
}

/// One observation per directly written object, in file order, across
/// every revision. Charges one work unit per object.
pub(crate) fn collect(
    document: &Document<'_>,
    budget: &mut WorkBudget,
) -> Facts<ObjectFramingFact> {
    let input = document.input();
    let mut observations = Vec::new();
    for object in &document.inventory().objects {
        if let Err(e) = budget.charge(BudgetKind::Work, 1) {
            return Facts {
                observations,
                completeness: strictpdf_core::Completeness::Incomplete(
                    IncompleteReason::BudgetExhausted { resource: e.kind },
                ),
            };
        }
        match framing(input, object) {
            Some(fact) => {
                let span = fact.first_irregularity().unwrap_or(object.span);
                observations.push(Observation {
                    provenance: Provenance::at(span)
                        .with_object(fact.object)
                        .with_revision(fact.revision),
                    fact,
                });
            }
            None => {
                return Facts {
                    observations,
                    completeness: strictpdf_core::Completeness::Incomplete(
                        IncompleteReason::Malformed {
                            at: Provenance::at(object.span).with_object(object.id),
                            detail: "inventoried object header could not be re-read",
                        },
                    ),
                };
            }
        }
    }
    Facts::complete(observations)
}

fn framing(input: &[u8], object: &PhysicalObject) -> Option<ObjectFramingFact> {
    let mut lexer = Lexer::new(input, LexerLimits::default());
    lexer.seek(object.span.start).ok()?;
    let number = lexer.next().ok()??;
    let generation = lexer.next().ok()??;
    let obj = lexer.next().ok()??;
    let header_ok = number.span.start == object.span.start
        && matches!(number.kind, TokenKind::Integer(_))
        && matches!(generation.kind, TokenKind::Integer(_))
        && matches!(&obj.kind, TokenKind::Keyword(k) if k == b"obj");
    let endobj = object.span.end.checked_sub(6)?;
    if !header_ok || input.get(endobj..object.span.end) != Some(b"endobj".as_slice()) {
        return None;
    }
    let gap = |start: usize, end: usize| {
        let span = ByteSpan { start, end };
        Gap {
            span,
            single_whitespace: span.len() == 1
                && input.get(start).copied().is_some_and(is_whitespace),
        }
    };
    Some(ObjectFramingFact {
        object: object.id,
        revision: RevisionId(u32::try_from(object.revision).unwrap_or(u32::MAX)),
        span: object.span,
        eol_before: eol_before(input, object.span.start),
        number_gap: gap(number.span.end, generation.span.start),
        generation_gap: gap(generation.span.end, obj.span.start),
        eol_after_obj: eol_at(input, obj.span.end).is_some(),
        eol_before_endobj: eol_before(input, endobj),
        eol_after_endobj: eol_at(input, object.span.end).is_some(),
    })
}
