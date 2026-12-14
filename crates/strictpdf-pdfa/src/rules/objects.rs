//! ISO 19005-3 §6.1.9 (indirect objects) and §6.1.13 (implementation
//! limits) rules that read physical object facts.

use strictpdf_verification::{EvidenceRequest, EvidenceSet, FactKind};

use super::{each, single};
use crate::{Clause, Rule, RuleId, RuleOutcome};

/// R-6.1.9-1: object number, generation and `obj` are separated by single
/// white-space characters; the object number and `endobj` start a line;
/// `obj` and `endobj` end one.
#[derive(Debug)]
pub(crate) struct ObjectSpacing;

impl Rule for ObjectSpacing {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.9-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.9")
    }

    fn description(&self) -> &'static str {
        "Indirect object headers use single white-space separators, and obj and endobj are framed by EOL markers."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::ObjectFraming)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        each(evidence.object_framing.as_ref(), |fact| {
            let what = if !fact.eol_before {
                "the object number is not preceded by an EOL marker"
            } else if !fact.number_gap.single_whitespace {
                "the object and generation numbers are not separated by a single white-space character"
            } else if !fact.generation_gap.single_whitespace {
                "the generation number and obj are not separated by a single white-space character"
            } else if !fact.eol_after_obj {
                "obj is not followed by an EOL marker"
            } else if !fact.eol_before_endobj {
                "endobj is not preceded by an EOL marker"
            } else if !fact.eol_after_endobj {
                "endobj is not followed by an EOL marker"
            } else {
                return None;
            };
            Some(format!(
                "object {} {}: {what}",
                fact.object.num, fact.object.generation
            ))
        })
    }
}

/// The largest number of indirect objects ISO 19005-3 Table 1 allows.
const MAX_INDIRECT_OBJECTS: u64 = 8_388_607;

/// R-6.1.13-7: at most 8 388 607 indirect objects.
#[derive(Debug)]
pub(crate) struct IndirectObjectCount;

impl Rule for IndirectObjectCount {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.13-7")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.13")
    }

    fn description(&self) -> &'static str {
        "The document has no more than 8388607 indirect objects."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::ObjectCount)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        single(evidence.object_count.as_ref(), |fact| {
            (fact.defined() > MAX_INDIRECT_OBJECTS).then(|| {
                format!(
                    "the cross-reference view defines {} indirect objects",
                    fact.defined()
                )
            })
        })
    }
}
