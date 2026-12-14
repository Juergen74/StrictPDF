//! ISO 19005-3 §6.1.10, §6.1.13 and §6.2.2: content streams.

use strictpdf_verification::{
    ContentContext, ContentStreamFact, EvidenceRequest, EvidenceSet, FactKind, InlineFilters,
};

use super::each;
use crate::{Clause, Rule, RuleId, RuleOutcome};

/// The deepest `q` nesting ISO 19005-3 §6.1.13 Table 1 allows.
const MAX_NESTING: usize = 28;

/// Names a content stream for a message.
fn describe(fact: &ContentStreamFact) -> String {
    let first = fact
        .streams
        .first()
        .map(|o| format!("{} {}", o.num, o.generation))
        .unwrap_or_default();
    match fact.context {
        ContentContext::Page { index } => format!("the content of page {}", index + 1),
        ContentContext::Form => format!("Form XObject {first}"),
        ContentContext::TilingPattern => format!("tiling pattern {first}"),
        ContentContext::Type3Glyph => format!("Type 3 glyph procedure {first}"),
        ContentContext::Appearance => format!("appearance stream {first}"),
        ContentContext::SoftMaskGroup => format!("soft-mask group {first}"),
        _ => format!("content stream {first}"),
    }
}

/// R-6.1.13-8: `q` nesting is at most 28, counted per content stream
/// (TN0010 A004: a Form XObject starts its own count).
#[derive(Debug)]
pub(crate) struct GraphicsStateNesting;

impl Rule for GraphicsStateNesting {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.13-8")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.13")
    }

    fn description(&self) -> &'static str {
        "Graphics state save (q) operators are nested at most 28 deep."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::ContentStreams)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let facts = evidence.content_streams.as_ref();
        let outcome = each(facts, |fact| {
            (fact.max_nesting > MAX_NESTING).then(|| {
                format!(
                    "{} nests q {} deep (at most {MAX_NESTING} allowed)",
                    describe(fact),
                    fact.max_nesting
                )
            })
        });
        // The rule is about q operators: content without any is not
        // subject to it (as veraPDF and 0.8 report it).
        let no_saves =
            facts.is_some_and(|f| f.observations.iter().all(|o| o.fact.max_nesting == 0));
        match outcome {
            RuleOutcome::Passed if no_saves => RuleOutcome::NotApplicable,
            outcome => outcome,
        }
    }
}

/// R-6.2.2-1: content streams use only operators ISO 32000-1 Annex A
/// defines. A `BX` … `EX` section does not excuse them.
#[derive(Debug)]
pub(crate) struct DefinedOperators;

impl Rule for DefinedOperators {
    fn id(&self) -> RuleId {
        RuleId("R-6.2.2-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.2.2")
    }

    fn description(&self) -> &'static str {
        "Content streams contain only operators defined in ISO 32000-1, even between BX and EX."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::UndefinedOperators)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let outcome = each(evidence.undefined_operators.as_ref(), |fact| {
            let section = if fact.in_compatibility_section {
                " inside BX/EX"
            } else {
                ""
            };
            Some(format!(
                "undefined operator {}{section}",
                String::from_utf8_lossy(&fact.operator)
            ))
        });
        // Every content stream was read and none has an undefined
        // operator: that is a pass, not "nothing to check".
        match outcome {
            RuleOutcome::NotApplicable => RuleOutcome::Passed,
            outcome => outcome,
        }
    }
}

/// R-6.2.2-2: content streams find their named resources in resources
/// explicitly associated with them (TN0010 A002, A003, A028).
#[derive(Debug)]
pub(crate) struct ExplicitResources;

impl Rule for ExplicitResources {
    fn id(&self) -> RuleId {
        RuleId("R-6.2.2-2")
    }

    fn clause(&self) -> Clause {
        Clause("6.2.2")
    }

    fn description(&self) -> &'static str {
        "Content streams use only resources from their explicitly associated Resources dictionary."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::InheritedResources)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let outcome = each(evidence.inherited_resources.as_ref(), |fact| {
            let source = match fact.context {
                ContentContext::Page { .. } => "an ancestor page tree node",
                _ => "the page",
            };
            Some(format!(
                "/{} resource /{} is taken from {source}",
                String::from_utf8_lossy(&fact.category),
                String::from_utf8_lossy(&fact.name)
            ))
        });
        // As for R-6.2.2-1: every reached stream was read.
        match outcome {
            RuleOutcome::NotApplicable => RuleOutcome::Passed,
            outcome => outcome,
        }
    }
}

/// Filters an inline image may use: ISO 32000-1 Table 6 and §8.9.7 (no
/// JBIG2 or JPX), less LZW and Crypt (ISO 19005-3 §6.1.10).
fn permitted_inline_filter(name: &[u8]) -> bool {
    matches!(
        name,
        b"ASCIIHexDecode"
            | b"AHx"
            | b"ASCII85Decode"
            | b"A85"
            | b"FlateDecode"
            | b"Fl"
            | b"RunLengthDecode"
            | b"RL"
            | b"CCITTFaxDecode"
            | b"CCF"
            | b"DCTDecode"
            | b"DCT"
    )
}

/// R-6.1.10-1: inline image filters are standard filters other than LZW
/// and Crypt, full names or abbreviations.
#[derive(Debug)]
pub(crate) struct InlineImageFilters;

impl Rule for InlineImageFilters {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.10-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.10")
    }

    fn description(&self) -> &'static str {
        "Inline image filters are standard filters other than LZW and Crypt."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::InlineImages)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        each(evidence.inline_images.as_ref(), |fact| {
            match &fact.filters {
                InlineFilters::Names(names) => names
                    .iter()
                    .find(|name| !permitted_inline_filter(name))
                    .map(|name| {
                        format!(
                            "inline image uses the filter {}",
                            String::from_utf8_lossy(name)
                        )
                    }),
                _ => Some("inline image filter is not a name or an array of names".to_owned()),
            }
        })
    }
}
